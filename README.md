# Tables spot-check document

`tables-spotcheck.designcraft` has 7 pages, one per "Needs the live app" Tables spot check.
Each page has a label at the top ("Spot check N: …") and the check's table below it,
already set up. Open the file in DesignCraft and do the "what to do" step.

Made on build 3f776e2e1 ([designcraft#4700](https://github.com/storytold/designcraft/pull/4700), the Tables rollup). The file was saved, then opened in a fresh app: 7 pages, and each page's table and state are present.

`tables-spotcheck.pdf` is the export of the same document (page 3's check uses it).

| Page | Sheet item | Scenario | What to look at | What to do |
|---|---|---|---|---|
| 1 | 1 | TBL-P03-S03 | Justify: the first line is at the cell top, the last line ends at the cell bottom, equal gaps between lines. The Rule Below follows the last line. | Row 2, column 1 holds two paragraphs, Vertical Justification = Justify, Rule Below on paragraph 2 (already set). Look at the spread of the lines. Add shading or a border on the paragraph: it stretches with the lines. |
| 2 | 2 | TBL-P03-S04 | The caret, selection and typed characters follow the turned (vertical) line. | Row 2, column 3 is rotated 90°. Click into the turned text, type, then drag-select part of it. |
| 3 | 4 | TBL-P03-S07 | The first body cell's edges show as overprint in the PDF; the other cells' edges do not. | The first body cell ("Apple") has a dashed stroke with Overprint Stroke on (already set). Open `tables-spotcheck.pdf` in a viewer with overprint preview (Acrobat Output Preview), or File > Export PDF from the app. |
| 4 | 10 | TBL-P08A-S02 | The Table panel shows each table's own fill and stroke. | A table nested in the first cell of an outer table. The inner table has a cyan fill and a magenta 3 pt stroke; outer cell (row 2, column 2) has a magenta fill. Open Window > Table, click in an inner cell, then in an outer cell. |
| 5 | 12 | TBL-P08A-S11 | Find Next goes to the text in the inner cell and the caret shows there. | The inner table holds "zebrafish" in its row 2, column 2. Edit > Find/Change: find `zebrafish`, scope Document, Find Next. |
| 6 | 17 | TBL-P10-S02 | The Cell Styles panel shows row Body+ and the caption; hovering Body+ shows "Overrides: Fill". | Cell style "Body" is applied to rows 2-5; the cell in row 3, column 2 has its own blue fill. Put the caret in that cell, open Window > Styles > Cell Styles and hover Body+. |
| 7 | 21 | TBL-P12-S12 | Scrolling the expanded 30 × 30 table in the Story Editor is smooth, with fields appearing as they come into view. | Click in the table's frame, press Cmd+Y (Story Editor), expand "Table: 30 rows, 30 columns", then scroll with the wheel and the scroll bar. |

