# Rebuild plan: KASSA in Rust

This is the plan the app was built from. The reference is the original Electron
app ("Kassasysteem"), which stays untouched in the folder next to this one.

## Goal

Same register, same behaviour, same data, but light enough for an old till.

| | Electron original | This project |
|---|---|---|
| UI engine | bundled Chromium | Slint, drawn on the CPU (no GPU or browser needed) |
| Database | SQLite in WebAssembly, rewrites the whole file on every change | native SQLite, real transactions |
| Printing / customer display | helper `.exe` started per print | direct Windows calls |
| Updates | manual reinstall | notification in the app, one click |

A WebView (Tauri) was rejected: it would still run Chromium underneath, which is
exactly the weight we want to lose, and WebView2 is discontinued on Windows 7.

## Compatibility rules

1. `kassa.db` is interchangeable with the Electron app in **both** directions:
   same tables, same columns, same stored values (`contant`, `pin`, `gemengd`,
   `beheerder`, `inkoop`, ...). Only the *display* is translated.
2. The database stays in rollback-journal mode, never WAL, because the Electron
   app cannot open WAL files.
3. The app has its own data folder (`%APPDATA%\KassaSystem`). Sharing the folder
   with a running Electron app could destroy data, as that app overwrites the
   whole file. On first start the app offers to copy the old data over.
4. Paired phones use the same API and QR format.

## Feature checklist (from the original source)

- Start: intro, first-run administrator setup or import, login (name, then PIN,
  4 or 6 digits, auto-submit), opening float or skip
- Register: categories, search (F3), product grid, VAT quick buttons, barcode
  field that keeps focus, cart, discount (amount or %), park/resume, refund,
  receipt history, open drawer
- Checkout: cash/card/split, exact + quick amounts, numpad, 5-cent cash
  rounding, customer, invoice numbering, change, print question
- Manage: categories, products, stock changes, suppliers, quick buttons, scan
  sessions, price tags as PDF in 5 sizes
- Customers; reports with CSV export and PIN-protected reset
- Settings: themes, language, licence, quick buttons, shop details with receipt
  preview, printer, staff, shift with X/Z report, retention, backups,
  export/import, customer display, phone pairing, erase everything
- Background: backup at start (last 3 kept), hourly retention clean-up, audit
  log, phone server with live sync

## Problems found in the original, fixed here

| Problem | Fix |
|---|---|
| Discount was not taken out of the VAT, so VAT reports were too high | Discount is spread over the lines; VAT is calculated on what was paid |
| Refunding a discounted item paid back the full price | Refund uses the price actually paid |
| The same receipt could be refunded again and again | Quantity already returned is subtracted |
| Cash refunds were not rounded to 5 cents | Same rounding as cash sales |
| Split cash/card could store a total different from what was paid | Total is the sum of both payments |
| Import replaced the database with any file you picked | File is checked first and a safety copy is made |
| Power loss during a save could destroy the database | Transactions with a journal |
| Two copies of the app could overwrite each other's data | Only one copy can run |

## Order of work

1. Data layer and calculations, with tests
2. Printing, customer display, price tags, phone server
3. Interface in English, Dutch as a translation
4. Updater, installer, GitHub Actions
5. Testing: unit tests, data round trip with the real Electron app, screenshots
   of every screen in both languages, a run of the real window
