---
title: Printers and drivers
description: Which settings count when the Print dialog and your printer both have one, and what to do when a print fails.
order: 45
---

The settings in the **Print** dialog win over the printer's own settings for the same thing.

## Which settings count

1. What you set in the **Print** dialog: copies, collating, two-sided, scaling, paper, color, and the pages and their order.
2. The printer's own options. On macOS and Linux they are in the **Print** dialog, under **Advanced**. On Windows they are in the printer's own dialog, behind the setup button next to the printer. A message first asks you to set what you can in the **Print** dialog.
3. The printer's defaults, for everything you left alone. **Two-sided:** and **Paper Size** have the choice **Printer default** for this.

On Windows, the two-sided and grayscale choices you make in the printer's own dialog are copied into the **Print** dialog when you click OK there. You can still change them afterwards. The paper you pick in the printer's own dialog is not used.

Leave the printer's own page layout features off, such as several pages per sheet, booklet or poster. DesignCraft already arranges the pages. On macOS and Linux, defaults you saved for a printer with `lpoptions`, such as several pages per sheet or odd pages only, don't change a job. A booklet or poster setting in the printer's driver does: the **Summary** warns you about it, and you can turn it off for the job under **Advanced**. To print a booklet, use **File**, then **Print Booklet…**.

## See or change the driver

The **Print** dialog names the driver under the printer when the system says which it is. To use another driver, change it in your system's printer settings, then choose the refresh button next to the printer.

## When a print fails

The dialog stays open and says what went wrong and what to try, with the system's own words last. When it isn't certain that the job failed, it asks you to check the printer's queue first, so that you don't print twice.

To keep the job as a file instead, choose **PDF File** at the end of the **Printer** menu, then **Save**. A document that is open, or a file that is linked in the one you print, can't be replaced this way.
