# Master Organizer

**Your apps installed in one go, and your files in order at last.**

Master Organizer installs the apps you always use in one go and gathers in a single window the tools to rename, find duplicates, sort and clean up your folders. One file, nothing else to install. Windows, Linux and macOS, interface in 27 languages.

Site: https://master-organizer.multiutility.space · Downloads: [Releases](../../releases)

Since 0.11.0 Master Organizer is written in Rust (window: [egui](https://github.com/emilk/egui)). Versions up to 0.10 were written in Python: their sources are still in `strumenti/`, kept for reference.

## Download

| System | File | Notes |
|---|---|---|
| Windows 10 and 11, 64-bit | `Master-Organizer-<version>-portable.exe` | One portable file: open it, even from a USB stick. Settings, history and downloaded tools stay in a `data` folder next to it |
| Windows 10 and 11, 64-bit | `Master-Organizer-<version>-setup.exe` | Installer, no administrator rights needed |
| Linux, 64-bit | `Master-Organizer-<version>-x86_64.AppImage` | Every distribution with glibc 2.28 or newer (Debian 10, Ubuntu 20.04, AlmaLinux 8 and later) |
| Debian, Ubuntu | `organizer_<version>_amd64.deb` | `sudo apt install ./organizer_<version>_amd64.deb` |
| Arch | `organizer-<version>-1-x86_64.pkg.tar.zst` | `sudo pacman -U organizer-<version>-1-x86_64.pkg.tar.zst` |
| Fedora, RHEL, AlmaLinux, openSUSE | `organizer-<version>-1.x86_64.rpm` | `sudo dnf install ./organizer-<version>-1.x86_64.rpm` (openSUSE: `sudo zypper install --allow-unsigned-rpm ./organizer-<version>-1.x86_64.rpm`) |
| Docker (any system) | `Master-Organizer-<version>-docker.tar.gz` and `-docker-compose.yml` | `docker load -i Master-Organizer-<version>-docker.tar.gz`, then `docker compose up -d` and open `http://localhost:6080`. The browser password is printed in `docker logs organizer` |
| Linux, 64-bit | `Master-Organizer-<version>-linux-x86_64` | The bare program, for those who package it themselves |
| macOS 12 or newer, Apple chip | `Master-Organizer-<version>-macos-arm64.dmg` | Open it and drag Master Organizer into Applications |
| macOS 12 or newer, Intel | `Master-Organizer-<version>-macos-x86_64.dmg` | Open it and drag Master Organizer into Applications |

Every file has a `.sha256` next to it. Check it before opening the file:

- Windows (PowerShell): `Get-FileHash .\Master-Organizer-<version>-portable.exe` and compare it with the `.sha256` file.
- Linux: `sha256sum -c Master-Organizer-<version>-x86_64.AppImage.sha256`
- macOS (Terminal): `shasum -a 256 -c Master-Organizer-<version>-macos-arm64.dmg.sha256`

Updates: when a new version comes out, the program offers to download and install it, only if you say yes. The file comes from the same site and is checked against a digital signature (Ed25519) before it is installed; without a valid signature nothing is installed. Inside Docker the program does not update itself: load the new image.

The macOS files are built by the `macOS Rust` workflow on GitHub's Macs, the Windows files by the `Windows Rust` workflow: see [Building](#building).

## What it does

One section for each job. Every section shows what it will do first; only what you leave ticked gets done.

| Section | What it does |
|---|---|
| Programs | Write your list of apps once; on every new PC it installs them all (winget on Windows, apt, dnf, zypper or pacman on Linux, Homebrew on a Mac), silently, skipping the ones already there. |
| Installed programs | Every program on the computer with its new version, when there is one. Update the ticked ones, or all of them with one click. |
| Rename | Find and replace (regular expressions too), numbering, letter case, accents, prefixes. Names from the date a photo was shot, from song tags, from the author and title of EPUBs and PDFs. |
| Duplicates | Byte-identical files, copies like `file (1).pdf` or `file_compressed.pdf`, identical folders across two drives, the same book in different formats. You choose which copy to keep. |
| Move and sort | Gather every PDF (or EPUB, or archive) scattered across subfolders; sort into folders from A to Z, by file type or by the date a photo was shot. |
| Cleanup | Keep only certain file types, remove those from a given period, delete folders left empty. |
| Integrity | Finds broken or truncated PDFs, EPUBs, comics, Kindle books and images before you need them. |
| Checksums | Stores the SHA-256 of every file and later finds the ones the disk has silently damaged. |
| Archives | Extracts zip, tar, 7z and rar in bulk, each into its own folder, or packs every folder into a zip. The archive is checked first; nothing lands outside the destination folder. |
| Problem names | Paths too long, names ending with a dot or a space, characters Windows does not accept, empty files: finds and fixes them. |
| PDFs and comics | Compresses PDFs with Ghostscript and keeps the result only if it is really smaller. Merges, splits and rotates PDFs, adds or removes a password. Turns folders of images into `.cbz` comics. |
| Media | Movies, TV shows, music, audiobooks, books, comics, manga and photos: media-server folder layout, details and artwork from open sources, missing items and skipped numbers. |
| Video and audio | Converts videos, DVDs and Blu-ray discs: you choose audio tracks and subtitles, keep the original audio where the format allows it, turn HDR into SDR, number TV episodes. Shows the time left and can put the computer to sleep or shut it down at the end. |
| Tags | Tags and cover art of mp3, m4a, flac, ogg and opus; PDF and EPUB metadata, in bulk. |
| Images | Change format (JPG, PNG, WebP, reads HEIC), shrink the size, remove the GPS location or all hidden data. Removing data from a JPG does not recompress it. |
| Analysis, Compare, Space | What takes up space, the largest files, two folders compared, a tile map of the disk. |
| Watch and Schedule | Sorts the new files of a folder by itself, or just tells you. Daily checks, always preview only. |
| History | Every rename, move and tag change is recorded. One click and the files are back as they were. |
| Protected folder | Locks a folder into one password-protected file (AES-256), file names hidden too, and opens it again. 7-Zip can open it as well. |
| Searchable PDFs | Reads the text in scans and photos of documents, in 27 languages: in the new PDF you can search and copy. All on your computer. |
| Watermark | A text or a logo on many photos and PDFs at once: position, transparency, diagonal or repeated. The originals stay as they were. |
| Music library | Finds songs with no artist, album, year or cover, fills them in and files them in Artist/Album folders. |
| Expiry rules | Rules such as “in Downloads, after 90 days, to the Recycle Bin”. Check them first, or let them run every day. |
| Monthly report | How much space is used, what has grown since last time and what can be freed, on one page. |
| Network | How much you are downloading and uploading right now, with a chart. Network adapters, router, DNS, connected programs and a speed test. |
| Disk health | Temperature, wear, hours and errors of every disk, with a verdict in plain words before it fails, and a daily check that warns you if one gets worse. |
| Temporary files and caches | How much space temporary files and browser caches take, and a cleanup of the ones you choose. |
| Startup programs | What starts by itself with the computer: turn it off and on again without uninstalling anything. |
| Locked files | Tells you which program is holding a file that won't move, and asks it to close. |
| Move to a new PC | Saves the list of installed programs and puts them all back on the new computer in one go. |
| PC specs | Processor, memory, graphics card, disks and system on one page, ready to copy when you ask for help. |
| Settings | 27 languages, named presets for each section, profiles, last values remembered. Drag a folder onto the window or open it from the right-click menu. |

## Built so you lose nothing

- **Preview first**: see every file, its new name and where it will go, before anything is touched.
- **Recycle Bin only**: nothing is deleted for good; whatever you remove waits in the system's Recycle Bin (Trash on a Mac). Drives without a Recycle Bin (network, USB sticks, cards) are not touched.
- **Never overwrite**: if a name is taken the file becomes `name (2).pdf`.
- **Everything can be undone** from the History section, swaps and chains of renames included.

## Command line

The same program also works without the window:

```
organizer --version
organizer --help
organizer --json duplicati contenuto <folder>
```

## Building

Requirements: Rust 1.100 or newer (releases are built with 1.100.1). Everything is in `rust/`:

```
cd rust
cargo build --release -p organizer
cargo test -p organizer --lib
cargo test -p organizer-core --features tutto --lib
cargo clippy -p organizer -p organizer-core --all-targets --features organizer-core/tutto
```

| Crate | Content |
|---|---|
| `organizer-core` | Everything that touches files, with its tests; no window |
| `organizer` | The window (egui/eframe) and the command line |
| `organizer-sito` | Generator of the website in `sito/` |
| `xtask` | Translation catalogs (`cargo run -p xtask -- lingue controlla`) |

Releases are built by scripts, never by hand:

- Windows: `rust\windows\rilascia_windows.ps1` (exe plus Inno Setup installer, built in a container).
- Linux: `rust\linux\rilascia_linux.ps1` (binary built on AlmaLinux 8 for glibc 2.28, AppImage, deb, Arch package, then tested on eleven distributions).
- macOS: the `macOS Rust` workflow (Actions tab, run by hand) builds and tests the dmg on Apple chip and Intel runners.
- Windows on GitHub: the `Windows Rust` workflow (Actions tab, run by hand) tests twice, builds the exe and the installer, and has them signed by SignPath when the repository has the `SIGNPATH_*` variables and secret.

Binaries are built with `cargo auditable`, so the list of crates they contain can be read back by vulnerability scanners. `rust/deny.toml` lists the accepted licenses and advisories (`cargo deny check`).

## Translations

The interface is written in Italian; the other 26 languages are in `rust/lingue/<code>.json`. A test fails if a text on screen has no translation.

## License

**Open source, GPL-3.0-or-later** (see `LICENSE`). Copyright (C) 2026 Master Organizer contributors. No warranty.

**Made with Claude**, Anthropic's AI model.

## Code signing policy

Windows releases are to be signed through the free code signing program for open source projects: free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). Until the program accepts the project, the Windows files are published unsigned.

- Signed files are built only by the `Windows Rust` workflow (`.github/workflows/windows-rust.yml`) on GitHub-hosted runners, from the source code in this repository, and each release is approved by hand before signing.
- Committers and reviewers: the members of this repository ([mawlll](https://github.com/mawlll)).
- Approvers: the owner of this repository ([mawlll](https://github.com/mawlll)).

Privacy: Master Organizer does not send any information to other networked systems unless you ask it to, for example when you install programs, download a tool or look up details in an online database. The only automatic connection is the new-version check: at most once a day it reads a small file from the website (`versione.json`), sends no data or identifier, and can be turned off in Settings. The Spotify section connects to Spotify only after you link a profile with your own app and Client ID: the login stays encrypted on your PC, copies are CSV files in the folder you choose, and writing to an account happens only when you ask for an import. The website's privacy policy is at https://master-organizer.multiutility.space/privacy.html.

## Third-party software

- Rust crates: listed in `rust/Cargo.lock`, licenses checked with `cargo deny` (`rust/deny.toml`).
- Not bundled, used if installed: Ghostscript (PDF compression), Tesseract (searchable PDFs), smartmontools (disk health on Linux and macOS), MediaInfo or ffprobe (media details), winget, apt, dnf, zypper, pacman, Homebrew (Programs sections).

## Data sources

TMDB (your own API key; this product uses the TMDB API but is not endorsed or certified by TMDB), MusicBrainz, Cover Art Archive, Open Library, AniList. Folder layouts follow what Jellyfin, Emby, Plex, Audiobookshelf, Calibre, Komga and Kavita expect. No code was copied from those projects.
