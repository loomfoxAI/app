//! The Program Status Protocol (OSC 7501): a program in the terminal reports `idle`, `working`,
//! `blocked`, `done` or `error` for itself (the root record) or for ids beneath it.
//! Spec: <https://www.superlogical.com/rex/docs/build/program-status>
//!
//! A program asks first with `OSC 7501 ; ? ST` and reports only once the terminal answers with
//! [`QUERY_REPLY`]. Claude Code does this (and then drops the spinner glyphs from its title).
//! The grammar, limits and record lifetimes follow Orca's reader (`src/shared/program-status/`).
//!
//! [`Scanner`] finds the sequences in a PTY stream without changing it, and [`ProgramRoot`] keeps
//! the root record. A new shell prompt (OSC 133 A) ends the program; a full reset (RIS) or a root
//! `state=clear` forgets it. The scanner also reports OSC 133 D (a command finished, with its exit
//! code) for shells whose integration sends it.

/// What a supporting terminal writes back to a query, and nothing else. The lists say exactly
/// which states and kinds this terminal takes.
pub const QUERY_REPLY: &[u8] = b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

const PREFIX: &[u8] = b"\x1b]7501;";
const PROMPT_START: &[u8] = b"\x1b]133;A";
const COMMAND_DONE: &[u8] = b"\x1b]133;D";
const FULL_RESET: &[u8] = b"\x1bc";
const MARKERS: [&[u8]; 4] = [PREFIX, PROMPT_START, COMMAND_DONE, FULL_RESET];

/// The spec caps a whole sequence at 4096 bytes; `ESC ] 7501 ;` and `ESC \` take 9 of them.
pub const MAX_BODY_BYTES: usize = 4087;
const MAX_KEY_BYTES: usize = 16;
const MAX_MSG_ENCODED: usize = 2732;
const MAX_MSG_DECODED: usize = 2048;
const MAX_TITLE_ENCODED: usize = 256;
const MAX_TITLE_DECODED: usize = 192;
const MAX_ID_LENGTH: usize = 128;
const MAX_ID_DEPTH: usize = 8;
const MAX_SEGMENT: usize = 32;
const MAX_APP_BYTES: usize = 32;
/// Bounds the `;key=value` options an OSC 133 mark may carry before its terminator.
const MAX_MARK_OPTIONS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

impl ProgramState {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "idle" => Self::Idle,
            "working" => Self::Working,
            "done" => Self::Done,
            "blocked" => Self::Blocked,
            "error" => Self::Error,
            _ => return None,
        })
    }

    /// `done` and `error` outlive the program that reported them, so the result stays to be seen.
    pub fn outlives_program(self) -> bool {
        matches!(self, Self::Done | Self::Error)
    }

    /// The live states, the only ones whose reports may carry `progress`.
    fn carries_progress(self) -> bool {
        matches!(self, Self::Working | Self::Blocked)
    }
}

/// What a `blocked` program waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

impl BlockedKind {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "permission" => Self::Permission,
            "question" => Self::Question,
            "auth" => Self::Auth,
            _ => return None,
        })
    }
}

/// One report. `state` is `None` for `state=clear`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// `None` addresses the root record.
    pub id: Option<String>,
    pub state: Option<ProgramState>,
    pub kind: Option<BlockedKind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Query,
    Report(Report),
}

/// The root record: how the program in front says it is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramStatus {
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    /// Who reported it, such as `claude-code`.
    pub app: Option<String>,
    /// What it is doing or waiting on, or its result.
    pub msg: Option<String>,
}

fn is_query(body: &str) -> bool {
    body.trim() == "?"
}

fn is_key(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase())
}

fn is_value(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b))
}

fn is_app(app: &str) -> bool {
    !app.is_empty() && app.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

fn is_valid_id(id: &str) -> bool {
    if id.len() > MAX_ID_LENGTH {
        return false;
    }
    let segments: Vec<&str> = id.split('/').collect();
    segments.len() <= MAX_ID_DEPTH
        && segments.iter().all(|segment| {
            (1..=MAX_SEGMENT).contains(&segment.len())
                && segment.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
        })
}

/// `0*(\d{1,3})`, as a number.
fn progress(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = text.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    (digits.len() <= 3).then(|| digits.parse().ok()).flatten()
}

/// Forgiving base64 (as `atob`): padding optional, the alphabet only.
fn base64(encoded: &str) -> Option<Vec<u8>> {
    let unpadded = encoded.trim_end_matches('=');
    if encoded.len() - unpadded.len() > 2 || unpadded.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(unpadded.len() * 3 / 4);
    let (mut bits, mut count) = (0u32, 0);
    for b in unpadded.bytes() {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

/// Decoded single-line text, or `None` when the report must be dropped whole.
fn decode_text(encoded: &str, max_decoded: usize) -> Option<String> {
    let bytes = base64(encoded)?;
    if bytes.len() > max_decoded {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text.chars().any(|c| matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))).then_some(text)
}

/// Parses the body between `OSC 7501;` and ST. `None` means ignore it (no state, a bad id, a
/// limit broken).
pub fn parse_body(body: &str) -> Option<Message> {
    if body.len() > MAX_BODY_BYTES {
        return None;
    }
    if is_query(body) {
        return Some(Message::Query);
    }
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    let (mut msg, mut title) = (None, None);
    for pair in body.split(':') {
        let Some((key, value)) = pair.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        // Per occurrence and before the grammar skip: a broken cap drops the report, even if a
        // good duplicate follows.
        if key.len() > MAX_KEY_BYTES
            || (key == "app" && value.len() > MAX_APP_BYTES)
            || (key == "msg" && value.len() > MAX_MSG_ENCODED)
            || (key == "title" && value.len() > MAX_TITLE_ENCODED)
            || (key == "id" && !is_valid_id(value))
        {
            return None;
        }
        // A malformed pair is skipped; the rest of the report still counts.
        if !is_key(key) || !is_value(value) {
            continue;
        }
        match key {
            "msg" => msg = Some(decode_text(value, MAX_MSG_DECODED)?),
            "title" => title = Some(decode_text(value, MAX_TITLE_DECODED)?),
            _ => pairs.push((key, value)),
        }
    }
    let last = |name: &str| pairs.iter().rev().find(|(key, _)| *key == name).map(|(_, value)| *value);
    let state = match last("state")? {
        "clear" => None,
        other => Some(ProgramState::parse(other)?),
    };
    let mut report = Report { id: last("id").map(str::to_string), state, ..Report::default() };
    if state == Some(ProgramState::Blocked) {
        report.kind = last("kind").and_then(BlockedKind::parse);
    }
    if state.is_some_and(ProgramState::carries_progress) {
        report.progress = progress(last("progress").unwrap_or_default()).filter(|n| *n <= 100).map(|n| n as u8);
    }
    report.app = last("app").filter(|app| is_app(app)).map(str::to_string);
    report.msg = msg.filter(|text| !text.is_empty());
    report.title = title.filter(|text| !text.is_empty());
    Some(Message::Report(report))
}

/// Something in the stream that touches the program's status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanEvent {
    /// `OSC 7501 ; ?`: answer it with [`QUERY_REPLY`].
    Query,
    Report(Report),
    /// OSC 133 A: the shell shows a new prompt, so the program before it ended.
    PromptStart,
    /// OSC 133 D: a command finished, with its exit code when the shell gave one.
    CommandFinished(Option<i32>),
    /// RIS (`ESC c`).
    FullReset,
}

/// A [`ScanEvent`] and where it ended: the index in the chunk just past it (0 when it ended in
/// bytes carried from the chunk before).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scanned {
    pub event: ScanEvent,
    pub offset: usize,
}

/// BEL, ST, or (as xterm does) an ESC that starts something else; `aborted` by CAN or SUB.
struct Terminator {
    index: usize,
    len: usize,
    aborted: bool,
}

/// Looks in `data[from..limit]`; `None` while the sequence could still complete. The bound keeps
/// an unterminated sequence's cost fixed.
fn find_terminator(data: &[u8], from: usize, limit: usize) -> Option<Terminator> {
    for index in from..limit.min(data.len()) {
        match data[index] {
            0x07 => return Some(Terminator { index, len: 1, aborted: false }),
            0x18 | 0x1a => return Some(Terminator { index, len: 1, aborted: true }),
            0x1b if index + 1 < data.len() => {
                let len = if data[index + 1] == b'\\' { 2 } else { 0 };
                return Some(Terminator { index, len, aborted: false });
            },
            _ => {},
        }
    }
    None
}

fn contains(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|window| window == needle)
}

/// The longest end of `data` that could still grow into a marker.
fn marker_prefix_carry(data: &[u8]) -> Vec<u8> {
    let Some(last) = data.iter().rposition(|&b| b == 0x1b) else { return Vec::new() };
    if data.len() - last >= PREFIX.len() {
        return Vec::new();
    }
    let suffix = &data[last..];
    if MARKERS.iter().any(|marker| marker.len() > suffix.len() && marker.starts_with(suffix)) {
        suffix.to_vec()
    } else {
        Vec::new()
    }
}

/// The exit code in an OSC 133 D's options (`;0`, `;1;aid=…`), if it has one.
fn exit_code(options: &[u8]) -> Option<i32> {
    let options = options.strip_prefix(b";")?;
    let field = options.split(|&b| b == b';').next()?;
    std::str::from_utf8(field).ok()?.trim().parse().ok()
}

/// Finds OSC 7501, OSC 133 A/D and RIS in one PTY stream, chunk by chunk. It changes nothing in
/// the stream.
#[derive(Debug, Default)]
pub struct Scanner {
    pending: Vec<u8>,
}

impl Scanner {
    pub fn scan(&mut self, data: &[u8]) -> Vec<Scanned> {
        if self.pending.is_empty() && !data.contains(&0x1b) {
            return Vec::new();
        }
        if self.pending.is_empty() && !MARKERS.iter().any(|marker| contains(data, marker)) {
            self.pending = marker_prefix_carry(data);
            return Vec::new();
        }
        let carried = self.pending.len();
        let mut combined = std::mem::take(&mut self.pending);
        combined.extend_from_slice(data);
        let offset_of = |end: usize| end.saturating_sub(carried);
        let mut events = Vec::new();
        let mut cursor = 0;
        while cursor < combined.len() {
            let Some(esc) = combined[cursor..].iter().position(|&b| b == 0x1b).map(|i| cursor + i) else { break };
            let rest = &combined[esc..];
            if rest.starts_with(FULL_RESET) {
                cursor = esc + FULL_RESET.len();
                events.push(Scanned { event: ScanEvent::FullReset, offset: offset_of(cursor) });
                continue;
            }
            if rest.starts_with(PROMPT_START) || rest.starts_with(COMMAND_DONE) {
                let done = rest.starts_with(COMMAND_DONE);
                let after = esc + PROMPT_START.len();
                let next = combined.get(after).copied();
                // The whole sequence: `133;AB` is another mark, and a split one must not end the
                // program early.
                let is_mark = matches!(next, Some(0x07 | 0x1b | b';'));
                let terminator = if is_mark { find_terminator(&combined, after, after + MAX_MARK_OPTIONS) } else { None };
                if let Some(terminator) = terminator {
                    cursor = terminator.index + terminator.len;
                    if !terminator.aborted {
                        let event = if done {
                            ScanEvent::CommandFinished(exit_code(&combined[after..terminator.index]))
                        } else {
                            ScanEvent::PromptStart
                        };
                        events.push(Scanned { event, offset: offset_of(cursor) });
                    }
                    continue;
                }
                if (next.is_none() || is_mark) && combined.len() - after < MAX_MARK_OPTIONS {
                    self.pending = combined[esc..].to_vec();
                    break;
                }
                cursor = after;
                continue;
            }
            if !rest.starts_with(PREFIX) {
                if rest.len() < PREFIX.len() {
                    self.pending = marker_prefix_carry(rest);
                    if !self.pending.is_empty() {
                        break;
                    }
                }
                cursor = esc + 1;
                continue;
            }
            let body = esc + PREFIX.len();
            let Some(terminator) = find_terminator(&combined, body, body + MAX_BODY_BYTES + 1) else {
                // +1: a trailing ESC may open the ST of a body already at the cap.
                let retainable = MAX_BODY_BYTES + usize::from(combined.ends_with(b"\x1b"));
                if combined.len() - body <= retainable {
                    self.pending = combined[esc..].to_vec();
                    break;
                }
                // Over the cap: dropped whole, and the scan goes on after the introducer.
                cursor = body;
                continue;
            };
            cursor = terminator.index + terminator.len;
            if terminator.aborted {
                continue;
            }
            let message = parse_body(&String::from_utf8_lossy(&combined[body..terminator.index]));
            match message {
                Some(Message::Query) => events.push(Scanned { event: ScanEvent::Query, offset: offset_of(cursor) }),
                Some(Message::Report(report)) => {
                    events.push(Scanned { event: ScanEvent::Report(report), offset: offset_of(cursor) })
                },
                None => {},
            }
        }
        events
    }
}

/// The root record, as the reports and the shell's marks leave it.
#[derive(Debug, Default)]
pub struct ProgramRoot {
    root: Option<ProgramStatus>,
}

impl ProgramRoot {
    /// Applies `event`; true when the root changed. Reports for ids beneath the root (a
    /// program's sub-tasks) leave it alone.
    pub fn apply(&mut self, event: &ScanEvent) -> bool {
        let next = match event {
            ScanEvent::Report(Report { id: Some(_), .. }) | ScanEvent::Query | ScanEvent::CommandFinished(_) => {
                return false;
            },
            ScanEvent::Report(report) => report.state.map(|state| ProgramStatus {
                state,
                kind: report.kind,
                app: report.app.clone(),
                msg: report.msg.clone(),
            }),
            // The program ended: only a result outlives it.
            ScanEvent::PromptStart => self.root.clone().filter(|root| root.state.outlives_program()),
            ScanEvent::FullReset => None,
        };
        let changed = next != self.root;
        self.root = next;
        changed
    }

    pub fn root(&self) -> Option<&ProgramStatus> {
        self.root.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes = text.as_bytes();
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    fn report(body: &str) -> Option<Report> {
        match parse_body(body)? {
            Message::Report(report) => Some(report),
            Message::Query => panic!("a query: {body}"),
        }
    }

    fn root(state: ProgramState) -> Report {
        Report { state: Some(state), ..Report::default() }
    }

    #[test]
    fn the_reply_lists_every_state_and_kind() {
        assert_eq!(
            QUERY_REPLY,
            b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\"
        );
        assert_eq!(parse_body("?"), Some(Message::Query));
        assert_eq!(parse_body(" ? "), Some(Message::Query));
    }

    #[test]
    fn parses_the_spec_example_with_a_base64_message() {
        let msg = "Apply 3 to add, 1 to change, 0 to destroy?";
        let body = format!("state=blocked:kind=permission:app=terraform:msg={}", b64(msg));
        assert_eq!(
            report(&body),
            Some(Report {
                state: Some(ProgramState::Blocked),
                kind: Some(BlockedKind::Permission),
                app: Some("terraform".into()),
                msg: Some(msg.into()),
                ..Report::default()
            })
        );
    }

    #[test]
    fn decodes_unpadded_base64_and_utf8() {
        let encoded = b64("déjà vu ✓");
        let body = format!("state=done:msg={}", encoded.trim_end_matches('='));
        assert_eq!(report(&body).unwrap().msg.as_deref(), Some("déjà vu ✓"));
    }

    #[test]
    fn ignores_reports_without_a_known_state_or_with_a_bad_id() {
        assert_eq!(parse_body("app=x"), None);
        assert_eq!(parse_body("state=paused"), None);
        assert_eq!(parse_body("state=working:id=a//b"), None);
        assert_eq!(parse_body(&format!("state=working:id={}a", "a/".repeat(8))), None);
    }

    #[test]
    fn drops_a_report_with_a_long_key_or_any_text_over_its_limit() {
        assert_eq!(parse_body(&format!("state=working:{}=v", "k".repeat(17))), None);
        let oversized = b64(&"x".repeat(2049));
        assert_eq!(parse_body(&format!("state=done:msg={oversized}:msg={}", b64("ok"))), None);
        assert_eq!(parse_body(&format!("state=done:title={}:title=e", b64(&"t".repeat(193)))), None);
        assert_eq!(parse_body(&format!("state=clear:app={}", "a".repeat(33))), None);
        assert_eq!(parse_body(&format!("state=clear:id={}:id=ok", "a".repeat(129))), None);
    }

    #[test]
    fn drops_text_over_its_limit_even_outside_the_value_grammar() {
        assert_eq!(parse_body(&format!("state=done:title={}!", "t".repeat(256))), None);
        assert_eq!(parse_body(&format!("state=done:msg={}!", "m".repeat(2732))), None);
        assert_eq!(report(&format!("state=done:title={}!", "t".repeat(255))), Some(root(ProgramState::Done)));
    }

    #[test]
    fn measures_keys_apps_and_text_in_utf8_bytes() {
        let idle = Some(root(ProgramState::Idle));
        assert_eq!(report(&format!("state=idle:{}=v", "é".repeat(8))), idle);
        assert_eq!(parse_body(&format!("state=idle:{}k=v", "é".repeat(8))), None);
        assert_eq!(report(&format!("state=idle:app={}", "é".repeat(16))), idle);
        assert_eq!(parse_body(&format!("state=idle:app={}a", "é".repeat(16))), None);
        assert_eq!(report(&format!("state=idle:title={}", "é".repeat(128))), idle);
        assert_eq!(parse_body(&format!("state=idle:title={}a", "é".repeat(128))), None);
    }

    #[test]
    fn caps_the_body_at_4087_bytes() {
        let at_cap = format!("state=idle:x={}", "é".repeat(2037));
        assert_eq!(at_cap.len(), 4087);
        assert!(parse_body(&at_cap).is_some());
        assert_eq!(parse_body(&format!("{at_cap}a")), None);
    }

    #[test]
    fn skips_bad_pairs_trims_and_takes_the_last_repeat() {
        let parsed = report(" state = idle :junk:K=v:app=a:app=b:x=has space").unwrap();
        assert_eq!(parsed, Report { app: Some("b".into()), ..root(ProgramState::Idle) });
    }

    #[test]
    fn kind_only_when_blocked_and_progress_only_while_live() {
        let working = report("state=working:kind=permission:progress=40").unwrap();
        assert_eq!((working.kind, working.progress), (None, Some(40)));
        assert_eq!(report("state=working:progress=101"), Some(root(ProgramState::Working)));
        assert_eq!(report("state=working:progress=0050").unwrap().progress, Some(50));
        assert_eq!(report("state=blocked:progress=000").unwrap().progress, Some(0));
        assert_eq!(report("state=working:progress=0101"), Some(root(ProgramState::Working)));
        assert_eq!(report("state=done:progress=50"), Some(root(ProgramState::Done)));
        assert_eq!(report("state=blocked:kind=unknown"), Some(root(ProgramState::Blocked)));
    }

    #[test]
    fn drops_the_report_for_control_characters_or_bad_base64() {
        assert_eq!(parse_body(&format!("state=done:msg={}", b64("two\nlines"))), None);
        assert_eq!(parse_body(&format!("state=done:title={}", b64("\u{85}"))), None);
        assert_eq!(parse_body("state=done:msg=a-b_"), None);
        assert_eq!(parse_body("state=done:msg=abcde"), None);
        // Bytes outside the value grammar make a bad pair, which is skipped rather than fatal.
        assert_eq!(report("state=done:msg=@@@@"), Some(root(ProgramState::Done)));
        assert_eq!(parse_body("state=done:msg=//4="), None, "0xff 0xfe is not UTF-8");
    }

    #[test]
    fn enforces_encoded_and_decoded_text_limits() {
        assert!(parse_body(&format!("state=done:title={}", b64(&"t".repeat(192)))).is_some());
        assert_eq!(parse_body(&format!("state=done:title={}", b64(&"t".repeat(193)))), None);
        assert!(parse_body(&format!("state=done:msg={}", b64(&"m".repeat(2048)))).is_some());
        assert_eq!(parse_body(&format!("state=done:msg={}", b64(&"m".repeat(2049)))), None);
    }

    #[test]
    fn clear_with_and_without_an_id() {
        assert_eq!(report("state=clear"), Some(Report::default()));
        assert_eq!(report("state=clear:id=build/test"), Some(Report { id: Some("build/test".into()), ..Report::default() }));
    }

    fn events(scanner: &mut Scanner, chunk: &[u8]) -> Vec<ScanEvent> {
        scanner.scan(chunk).into_iter().map(|scanned| scanned.event).collect()
    }

    #[test]
    fn scans_queries_and_reports_ended_by_st_or_bel() {
        let mut scanner = Scanner::default();
        let chunk = b"hi\x1b]7501;?\x1b\\\x1b[c text \x1b]7501;state=working\x07 more";
        let scanned = scanner.scan(chunk);
        assert_eq!(scanned[0], Scanned { event: ScanEvent::Query, offset: 12 });
        assert_eq!(&chunk[..12], b"hi\x1b]7501;?\x1b\\", "the query ends before the DA1 query");
        assert_eq!(scanned[1].event, ScanEvent::Report(root(ProgramState::Working)));
        assert_eq!(scanned.len(), 2);
    }

    #[test]
    fn a_sequence_split_across_chunks_is_found_once() {
        let mut scanner = Scanner::default();
        assert_eq!(events(&mut scanner, b"out\x1b]75"), vec![]);
        assert_eq!(events(&mut scanner, b"01;state=do"), vec![]);
        let scanned = scanner.scan(b"ne\x1b\\tail");
        assert_eq!(scanned, vec![Scanned { event: ScanEvent::Report(root(ProgramState::Done)), offset: 4 }]);
        // A lone ESC at the end of a chunk is carried too.
        assert_eq!(events(&mut scanner, b"x\x1b"), vec![]);
        assert_eq!(events(&mut scanner, b"]7501;?\x07"), vec![ScanEvent::Query]);
    }

    #[test]
    fn can_or_sub_aborts_a_sequence() {
        let mut scanner = Scanner::default();
        assert_eq!(events(&mut scanner, b"\x1b]7501;state=error\x18\x1b]7501;state=idle\x1a"), vec![]);
    }

    #[test]
    fn finds_prompt_marks_command_exits_and_resets() {
        let mut scanner = Scanner::default();
        let chunk = b"\x1b]133;D;1\x07\x1b]133;A\x1b\\\x1b]133;AB\x07\x1b]133;D\x07\x1bc";
        assert_eq!(
            events(&mut scanner, chunk),
            vec![
                ScanEvent::CommandFinished(Some(1)),
                ScanEvent::PromptStart,
                ScanEvent::CommandFinished(None),
                ScanEvent::FullReset
            ]
        );
        assert_eq!(events(&mut scanner, b"\x1b]133;D;0;aid=7\x1b\\"), vec![ScanEvent::CommandFinished(Some(0))]);
        assert_eq!(events(&mut scanner, b"\x1b]133;"), vec![]);
        assert_eq!(events(&mut scanner, b"A\x07"), vec![ScanEvent::PromptStart]);
    }

    #[test]
    fn an_overlong_body_is_dropped_and_scanning_goes_on() {
        let mut scanner = Scanner::default();
        let mut chunk = b"\x1b]7501;state=idle:x=".to_vec();
        chunk.extend(std::iter::repeat_n(b'a', MAX_BODY_BYTES + 10));
        chunk.extend(b"\x07\x1b]7501;state=working\x07");
        assert_eq!(events(&mut scanner, &chunk), vec![ScanEvent::Report(root(ProgramState::Working))]);
    }

    #[test]
    fn the_root_follows_reports_and_outlives_its_program_only_with_a_result() {
        let mut program = ProgramRoot::default();
        let state = |program: &ProgramRoot| program.root().map(|root| root.state);
        assert!(program.apply(&ScanEvent::Report(root(ProgramState::Working))));
        assert!(!program.apply(&ScanEvent::Report(root(ProgramState::Working))), "a repeat is no change");
        let child = Report { id: Some("sub".into()), ..root(ProgramState::Error) };
        assert!(!program.apply(&ScanEvent::Report(child)), "a sub-task leaves the root");
        assert!(program.apply(&ScanEvent::PromptStart));
        assert_eq!(state(&program), None, "a working program that ended says nothing more");
        program.apply(&ScanEvent::Report(root(ProgramState::Error)));
        assert!(!program.apply(&ScanEvent::PromptStart));
        assert_eq!(state(&program), Some(ProgramState::Error), "its result stays");
        assert!(program.apply(&ScanEvent::Report(Report::default())), "state=clear");
        assert_eq!(state(&program), None);
        program.apply(&ScanEvent::Report(root(ProgramState::Done)));
        assert!(program.apply(&ScanEvent::FullReset));
        assert_eq!(state(&program), None);
    }
}
