# KassaSystem

A light point of sale for small shops, written in Rust. One program of about
18 MB that uses some 40 MB of memory, made to run well on old cash registers.
English by default, Dutch can be chosen in the settings.

![The register](docs/images/register.png)

| Reports | Paying (Dutch, dark theme) |
| --- | --- |
| ![Reports](docs/images/reports.png) | ![Paying](docs/images/pay-dutch-dark.png) |

## Install

1. Download `KassaSystem-Setup.exe` from the
   [latest release](https://github.com/ONCExDEV/kassasystem/releases/latest) and run it.
   No administrator rights are needed.
2. Windows may warn about an unknown publisher, because the program is not
   signed. Choose *More info* > *Run anyway*.
3. Choose a PIN, or import the data of an existing register.

`KassaSystem.exe` from the same page also works without installing.

It is built for 64-bit Windows 7 SP1 and newer. Every build is checked for
system functions that Windows 7 lacks.

## Updates

The app looks for a new version at start and every six hours. A bar at the top
then offers **Update now**: it downloads the new version, checks it, replaces
itself and restarts. Your data stays as it is. You can also check by hand at
Settings > General.

## Moving from the old Kassasysteem app

On first start the app finds the data of the old (Electron) app on the same
computer and offers to take it over. From another computer: export there, then
choose *Import data from a file* here. The database format is the same, so it
also works the other way round. The old app and its data are never changed.

## What it does

- Scanning, product buttons, buttons for loose amounts, discount, parked receipts
- Cash with Dutch 5 cent rounding, card, split payment, invoices, refunds
- Products, categories, stock with warnings, suppliers, customers
- Price tags with barcodes as PDF in five sizes
- Staff with PIN codes; opening and closing the register with X and Z reports
- Reports with VAT breakdown, export to CSV
- ESC/POS receipt printer, cash drawer and serial customer display
- A phone page on the local network to scan and add products, synchronised live
- A phone as the barcode scanner of the register
- A keyboard on the screen for touch screens, in every text field
- Automatic backups; export and import of everything in one file
- Five colour themes

## The phone page

Scan the QR code at Settings > Advanced with a phone on the same Wi-Fi. The
first time, the phone warns that it does not know the register: phones only
allow the camera over https, and no official authority hands out certificates
for a computer in a shop. Continue once, then tap the green bar on the page. It
explains in a few steps how to let the phone trust this register. From then on
the page opens without a warning at `https://kassa.local:3939`, also when the
router gives the computer another address.

A phone can also be the scanner of the register: what it scans goes straight into
the cart. The button below your name opens *My preferences*, with the QR code for
it. The administrator can always do this and chooses at Settings > Staff who else
may. Such a phone can do nothing but scan.

Every register makes its own certificate authority. It is limited to `.local`
names and private network addresses, so it cannot be used to imitate real
websites. Its key stays in `%APPDATA%\KassaSystem\mobile-cert`.

## Your data

Everything is in `%APPDATA%\KassaSystem`, on your own computer: `kassa.db`
(SQLite) and the last three backups. The only thing the app uses the internet
for is looking for updates on GitHub. PIN codes are stored readable in the
database, as in the old app, so keep export files safe.

## When something goes wrong

If the program stops unexpectedly, it shows why and saves that in
`%APPDATA%\KassaSystem\crash.txt`, with the last steps from `kassa.log` next to
it. That text says where to look.

## Building

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```
cargo run                                   # start
cargo run --example demo_data -- demo       # make a folder with demo data (PIN 1234)
cargo test                                  # everything, including the interface
```

Set `KASSA_DATA_DIR` to a folder to run with other data. The interface test
clicks through the whole app without a window and leaves a picture of every
screen, in both languages and several sizes, in `shots/`.

The release build that also runs on Windows 7 (PowerShell):

```
$env:RUSTC_BOOTSTRAP = 1
rustup component add rust-src
cargo build --release --bin KassaSystem -Zbuild-std=std,panic_abort --target x86_64-win7-windows-msvc
```

### Releasing

Push to `main`. GitHub Actions tests, builds and publishes a release one patch
version higher than the last; registers offer it by themselves. If a test
fails, nothing is released. For a bigger step, raise `version` in `Cargo.toml`.
Changes to documentation alone do not make a release.

### Where things are

| Folder | Contents |
| --- | --- |
| `ui/` | The interface, in [Slint](https://slint.dev) |
| `src/app/` | What the interface does |
| `src/` | Calculations, database, receipts, devices, phone server, updates |
| `mobile/` | The page for phones |
| `lang/` | The Dutch translation; a test fails when a text is missing |
| `docs/PLAN.md` | Design and the choices behind it |

## Third-party parts

<a href="https://slint.dev"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/MadeWithSlint-logo-dark.svg">
  <img alt="Made with Slint" src="docs/images/MadeWithSlint-logo-light.svg" height="60">
</picture></a>

The interface is made with [Slint](https://slint.dev) (royalty-free licence).
The phone page reads barcodes with
[zxing-wasm](https://github.com/Sec-ant/zxing-wasm) (MIT), which contains
[zxing-cpp](https://github.com/zxing-cpp/zxing-cpp) (Apache 2.0).

## License

Copyright (C) 2026 ONCExDEV

Licensed under the [GNU Affero General Public License v3.0](LICENSE). You may use, change and share it, but anything you distribute or offer over a network that is based on it must also be released under the AGPL-3.0 with its source code.
