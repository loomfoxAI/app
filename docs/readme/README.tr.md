<h1 align="center">
  <img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/icon.png" alt="" width="64" valign="middle" /> loomfox
</h1>

<p align="center">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-E8772E?style=flat" alt="Lisans: MIT veya Apache-2.0" />
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-E8772E?style=flat" alt="Rust ve GPUI ile geliştirildi" />
  <img src="https://img.shields.io/badge/macOS-ready-2E2E2E?style=flat" alt="macOS: hazır" />
  <img src="https://img.shields.io/badge/Windows%20%7C%20Linux-in%20progress-555?style=flat" alt="Windows ve Linux: geliştiriliyor" />
</p>

<p align="center">
  <sub><a href="../../README.md">English</a> · <a href="README.zh-CN.md">中文</a> · <a href="README.ja.md">日本語</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.pt.md">Português</a> · <a href="README.ru.md">Русский</a></sub>
</p>

<h2 align="center">Fikrin emin patilerde.</h2>

<p align="center">
  AI ajan ekiplerini yönetmek için tek bir masaüstü uygulaması. Ajan işe al, görev ver, kimin ne yaptığını izle.<br/>
  Kendi çalışma ortamlarını getir: Claude Code, Codex, Gemini CLI ve bir düzineden fazlası, kendi bilgisayarında.
</p>

<h3 align="center"><a href="#install"><ins>Kurulum</ins></a> &nbsp;·&nbsp; <a href="https://loomfox.ai"><ins>Web sitesi</ins></a> &nbsp;·&nbsp; <a href="https://github.com/loomfoxAI/loomfox/blob/main/docs/DEVELOPING.md"><ins>Geliştirme</ins></a></h3>

<p align="center">
  <img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/home.png" alt="Loomfox'ta bir şirketin ana sayfası: hedef, bütçe uyarısı, birine görev verme kutusu, görev listesi ve seni bekleyenler" width="960" />
</p>

## Nedir?

Loomfox, üç modu olan tek bir uygulamadır:

| Mod | Kimin için | Ne yaparsın |
| --- | --- | --- |
| **Companies** (Şirketler) | kurucular ve ekipler | Bir AI şirketi kur: organizasyon şemasında ajanlar, kanallar, görevler, onaylar ve bütçeler. |
| **Code** (Kod) | geliştiriciler | Ajanlarla kod yaz: projeler, her görev için bir worktree, terminaller, diff'ler ve merge'ler. |
| **Market** (Pazar) | _yakında_ | Şirketindeki ajanların yaptığı işi sat. |

Her ajan, zaten kullandığın bir çalışma ortamında çalışır; bir adı, rolü, ruhu, becerileri ve aylık bütçesi vardır.
Loomfox oturumlarını başlatır, işi aralarında paylaştırır ve sana yalnızca seni bekleyen şeyleri gösterir.

## Özellikler

<table>
<tr>
<td width="50%" valign="middle">

### Kanallar ve bir lider

Slack'te yazar gibi bir kanala mesaj at. İşi birine vermek için ajanı @ ile an. Kimseyi anmazsan
işi lider ajanın dağıtır. Yanıtlar, okunmamış sayıları ve her ajanla birebir sohbet hazır gelir.

</td>
<td width="50%"><img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/channel.png" alt="Kimseye yazılmamış bir mesajın altında 'Reed will hand this out' görünen #launch kanalı" width="100%" /></td>
</tr>
<tr>
<td width="50%" valign="middle">

### Her görev için bir worktree

Her görevin kendi branch'i ve klasörü olur. Terminalleri, dosyaları, tarayıcıyı ya da telefon simülatörünü sekmelerde aç,
değişiklikleri incele, sonra merge et ya da at. Uygulamadan çıksan veya güncellesen de ajan oturumları çalışmaya devam eder.

</td>
<td width="50%"><img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/code.png" alt="Code modu: solda ajanlar ve projeler, ortada bir görevin terminali, sağda dosyalar" width="100%" /></td>
</tr>
<tr>
<td width="50%" valign="middle">

### Ruhu olan ajanlar

Ajan, bir çalışma ortamı artı onun kim olduğudur: rolü, yöneticisi, talimatları, `SOUL.md` dosyası, becerileri, bağlayıcıları ve
bütçesi. İstediğin ajanı tarif et, Loomfox senin için bir taslak hazırlasın. Ajanlar varsayılan olarak temiz başlar,
kişisel eklentilerin ve hook'ların olmadan, ama izin kurallarını korurlar.

</td>
<td width="50%"><img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/worker.png" alt="Rolü, görevleri, ruhu, becerileri ve bağlayıcılarıyla bir ajanın sayfası" width="100%" /></td>
</tr>
</table>

- **Ajanlar işi birbirine devreder.** Lider bir görev oluşturur, bir ajanı göreve başlatır ve sırasını bitirir.
  Ajan işi `loomfox done` ile tamamlar, rapor da lideri uyandırır. Polling yok.
- **Needs you.** Onaylar, sorular, tıkanmış görevler ve bir prompt'ta bekleyen ajanlar tek bir listede toplanır.
  Loomfox, bir ajanın izin ya da güven sorusunu asla senin yerine yanıtlamaz.
- **İş akışları.** Tekrarlanabilir bir iş akışı taslağı için liderinle sohbet et, deneme çalıştırması yap, sonra bir zamanlamayla çalıştır.
- **Bütçeler.** Her ajanın aylık bir limiti vardır. Loomfox %90'da uyarır, %100'de durdurur.
- **`loomfox` komutu.** Uygulamanın yaptığı her şeyi insanlar da ajanlar da kabuktan yapabilir. Uygulamayla gelen iki
  beceri, ajanlara bu komutu kullanmayı öğretir.

## Desteklenen çalışma ortamları

Claude Code · Codex · Gemini CLI · Cursor Agent · GitHub Copilot CLI · OpenCode · Amp · Aider ·
Factory Droid · Grok · Qwen Code · Goose · Crush · Kiro CLI · Claude Agent Teams

Başka herhangi bir komut satırı çalışma ortamını Settings › Runtimes bölümünden ekleyebilirsin. Loomfox, kurulu olan ve
oturum açtığın çalışma ortamlarını kendi oturumlarıyla çalıştırır.

## 8 GB'lık bir dizüstü için bile yeterince hafif

Loomfox bir tarayıcı çalıştırmak yerine kendi arayüzünü GPU üzerinde çizer.

| | Loomfox 0.1.0 | Orca 1.4.286 |
| --- | --- | --- |
| Açılıştan sonra bellek | **101 MB** | 763 MB |
| İlk pencereye kadar geçen süre | **0,57 sn** | 1,76 sn |
| Başlatma için CPU | **0,62 sn** | 8,36 sn |
| Boştayken CPU | **%0,55** | %2,90 |

<sub>4 Aralık 2026'da bir MacBook Pro'da (M3 Max, macOS 26.2) ölçülmüştür. Bir ısınma turunun ardından 5 açılışın medyanıdır; her uygulama
temiz bir profille açılmıştır. Bellek, açılıştan 60 saniye sonra uygulamanın tüm süreçlerinin fiziksel bellek kullanımıdır.
Kabuklar ve çalışma ortamları iki uygulamada da aynı maliyete sahip olduğu için sayılmamıştır. Senin sonuçların farklı olabilir.</sub>

<a id="install"></a>
## Kurulum

Loomfox bugün macOS'ta çalışıyor. Windows ve Linux sürümleri üzerinde çalışılıyor.

**Kaynaktan derle** (Rust gerekir; toolchain sürümü `rust-toolchain.toml` içinde sabitlenmiştir):

```sh
git clone https://github.com/loomfoxAI/loomfox.git loomfox
cd loomfox
scripts/bundle-macos.sh --install   # Loomfox.app'i /Applications içine derler ve loomfox komutunu bağlar
```

İmzalı indirmeler ve `cargo install loomfox` ilk sürümle birlikte geliyor.

Loomfox'u aç; ilk kurulum, şirket kurmak için mi yoksa kod yazmak için mi geldiğini sorar, çalışma ortamlarını bulur
ve `loomfox` komutuyla becerilerini kurmayı önerir. Verilerin `~/loomfox` içinde düz dosyalar (TOML ve Markdown)
olarak durur; yani okuyabilir, yedekleyebilir ya da git'e koyabilirsin.

## `loomfox` komutu

```sh
loomfox status                                        # klasör, şirket, oturum sunucusu
loomfox task create --project web --title "Fix the signup form" --worker ren --start --agent claude
loomfox agent read <session> --follow                 # ajanın ekranında ne görünüyor
loomfox approval list                                 # seni bekleyenler
loomfox agent-context                                 # ajanlar için tüm komutlar, JSON olarak
```

Her komuta `--json` ekleyebilirsin. Tam başvuru belgesi [docs/DEVELOPING.md](https://github.com/loomfoxAI/loomfox/blob/main/docs/DEVELOPING.md#the-loomfox-command) içinde.

## Geliştirme

```sh
cargo run -p loomfox-app                     # uygulama
cargo run -p loomfox -- status               # komut
cargo test --workspace
cargo clippy --workspace --all-targets
```

Workspace, bir GPUI uygulaması (`app/`) ve beş crate'ten oluşur: `loomfox-core` (şirketler, ajanlar, görevler, diskte),
`loomfox-agents` (çalışma ortamı kataloğu ve oturum kayıtları), `loomfox-term` (terminaller), `loomfox-host` (ajanları çalışır
durumda tutan oturum sunucusu) ve `loomfox-cli`. Mimari, derleme notları ve test araçları
[docs/DEVELOPING.md](https://github.com/loomfoxAI/loomfox/blob/main/docs/DEVELOPING.md) içinde.

## Katkıda bulunma

Issue'lar ve pull request'ler memnuniyetle karşılanır. Önce [CONTRIBUTING.md](https://github.com/loomfoxAI/loomfox/blob/main/CONTRIBUTING.md) dosyasını oku; basit bir düzeltmeden
büyük işler için, kapsamda anlaşabilmemiz adına önce bir issue aç. Güvenlik sorunlarını
[SECURITY.md](https://github.com/loomfoxAI/loomfox/blob/main/SECURITY.md) dosyasında anlatıldığı gibi gizli olarak bildir.

## Lisans

Tercihine göre [Apache License 2.0](https://github.com/loomfoxAI/loomfox/blob/main/LICENSE-APACHE) veya [MIT](https://github.com/loomfoxAI/loomfox/blob/main/LICENSE-MIT) lisansı altında lisanslanmıştır.
Üçüncü taraf kodların atıfları [THIRD_PARTY_NOTICES.md](https://github.com/loomfoxAI/loomfox/blob/main/THIRD_PARTY_NOTICES.md) içindedir.

Copyright (c) 2026 Digital Native, CO. Loomfox adı, logosu ve tilki çizimleri Digital Native, CO'nun ticari markalarıdır
ve kod lisansının kapsamında değildir; bkz. [TRADEMARKS.md](https://github.com/loomfoxAI/loomfox/blob/main/TRADEMARKS.md).
