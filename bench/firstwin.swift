// Prints milliseconds from launch until a process in the given pid set owns an
// on-screen window at least 400x300. Usage: firstwin <timeout_s> <launch command...>
// The launched process's own pid and any process whose path contains <match>
// (env FIRSTWIN_MATCH) count as owners.
import Foundation
import CoreGraphics

let args = CommandLine.arguments
let timeout = Double(args[1])!
let match = ProcessInfo.processInfo.environment["FIRSTWIN_MATCH"] ?? ""
let p = Process()
p.executableURL = URL(fileURLWithPath: args[2])
p.arguments = Array(args.dropFirst(3))
p.standardOutput = FileHandle.nullDevice
p.standardError = FileHandle.nullDevice
let start = DispatchTime.now().uptimeNanoseconds
try p.run()

func ownerPath(_ pid: Int32) -> String {
    var buf = [CChar](repeating: 0, count: 4096)
    proc_pidpath(pid, &buf, 4096)
    return String(cString: buf)
}

while true {
    let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6
    if elapsed > timeout * 1000 { print("timeout \(p.processIdentifier)"); exit(1) }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    for w in list {
        guard let pid = w[kCGWindowOwnerPID as String] as? Int32,
              let b = w[kCGWindowBounds as String] as? [String: Double],
              (b["Width"] ?? 0) >= 400, (b["Height"] ?? 0) >= 300 else { continue }
        if pid == p.processIdentifier || (!match.isEmpty && ownerPath(pid).contains(match)) {
            print(String(format: "%.0f %d", elapsed, p.processIdentifier))
            exit(0)
        }
    }
    usleep(5000)
}
