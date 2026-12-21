# Hand-test files for DesignCraft build 42da89141

Build: aiongg `foundations-handtest` 42da89141 (Tables and Foundations together, with the Foundations audit fixes).

Open `spot-checks.html` first, in a browser. It lists 82 items. Items 1 to 18 (Recheck) are the
changes of this build: 1 to 12 since the previous test build, 13 to 18 the Foundations audit fixes.
Items 19 to 82 are the rest of the sheet. The first step of every item starts with one line:
`Open: handtest-all.designcraft, page N`, `Open: spot-files/<file>`,
`Open: nothing, the screenshot is the check`, or `New document`.

## Files
- `spot-checks.html`: the sheet. Screenshots are embedded; links point at the files below.
- `handtest-all.designcraft`: one 23-page test document. Pages 1-11 are Tables (1-7 spot checks,
  8-10 anchored and placed frames, 11 Table panel and Control bar); pages 12-16 are Foundations
  (12 colour proof, 13 effects, 14 inks, 15 structure tags, 16 styles); pages 17-23 are for the
  Recheck items (17 table wider than its frame, 18 capped row and turned page number, 19 table with its
  own fills and edge, 20 table style applied, 21 style group Outer/Inner, 22 glyph text, 23 buttons).
  Each page's top frame says what to do.
- `handtest-all.pdf`: PDF export of that document (page 3: overprint stroke check).
- `spot-files/`: files that must be opened on their own.
  - `inter-s05.pdf`, `inter-s06-before.pdf`, `inter-s10.pdf`, `inter-s10-x4.pdf`, `inter-s13.pdf`,
    `inter-s13-x4.pdf`, `inter-s14.pdf`, `inter-s14-x4.pdf`: PDFs with button actions (open in a PDF viewer; the `-x4` files are the comparison exports).
  - `struct-s11-a.pdf`, `struct-s11-b.pdf`, `struct-s12-a.pdf`, `struct-s12-b.pdf`, `struct-s13.pdf`, `struct-s16.pdf`: tagged PDFs (open in a viewer that shows the structure tree).
  - `inter-s16.designcraft`: document saved by the previous build.
  - `style-source.designcraft`: styles to load or drop onto a window (Foundations STYLE items).
  - `p03-s06.pdf`, `p08a-clip.pdf`, `p08a-clip.png`: Tables exports to look at.
  - `p10-A.designcraft`: Cell Styles / Table Styles captions (P10-S09, S10).
  - `prices.xlsx`: spreadsheet to compare with the imported table (P07).
  - `swatch-a.png`, `swatch-b.png`: images to load with File > Place (page 10).
