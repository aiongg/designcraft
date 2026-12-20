# Wave 1 spot checks (build foundations-handtest fed957cca)

Open `spot-checks.html` in a browser. It holds all 27 items with their screenshots embedded, numbered by package.

- 11 items: the screenshot is enough.
- 7 items: need the live app; the sheet gives 3 short steps each.
- 9 items (INTER S05, S06, S10, S13, S14; STRUCT S11, S12, S13, S16): open the linked PDF in `spot-files/` with a PDF viewer. They become automatic once craft-libs#10155 lands.

Files in `spot-files/`:
- `inter-s16.designcraft`: the test document for item 14 (FND-INTER-S16).
- `inter-*.pdf`, `struct-*.pdf`: the exports for the 9 PDF items.

Known gaps, not failures: FX-S06's screen-reader text (craft-libs#10188). FND-LINK-S16 has no screenshot: it opens other applications, so the sheet gives its steps instead.
