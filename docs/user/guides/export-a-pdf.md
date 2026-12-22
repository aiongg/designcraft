---
title: Export a PDF
description: Export your DesignCraft document as a PDF for desktop printing, a print shop, screen or archive.
order: 40
verified: 0.22.0
---

Choose **File**, then **Export…**, pick the PDF format, choose a **Preset**, click **Export** and name the file.

Shortcuts on this page use Ctrl. On macOS, use Cmd instead of Ctrl.

## Steps

1. Open **Export PDF**.
2. Pick a **Preset** (see the table below), or a **Standard** and a **Compatibility** (the PDF version) of your own. A version the standard doesn't allow is greyed.
3. Choose a section in the list on the left, and set what you need:
   - **General**: the pages (**All**, or **Range** with page names such as `1-3, 5`), **Pages** or **Spreads**, separate files, how a viewer opens the file, layers, and what to include.
   - **Compression**: for color, grayscale and monochrome images, the resolution they are downsampled to and how they are compressed. **Crop Image Data to Frames** leaves out what a frame hides.
   - **Marks and Bleeds**: the marks your printer asks for, or **All Printer's Marks** for all five, with their type, weight and offset. **Use Document Bleed Settings** exports the document's bleed; untick it to type a bleed for this export. **Include Slug Area** also exports what lies in the slug.
   - **Output**: color conversion, the destination profile, which profiles the file carries, and the output intent of a PDF/X file. **Simulate Overprint** writes each page as a picture that shows overprinting inks mixed, for a proof on screen; it needs the sRGB destination and no standard.
   - **Advanced**: when a font is embedded with every glyph, and the transparency flattener.
   - **Security**: passwords, and what a reader may do.
   - **Summary**: what to check before you export (see [Check before you export](#check-before-you-export)), every setting that differs from the preset, and warnings. **Save Summary…** writes the settings to a text file.
4. Click **Export**, then choose where to save. The file name starts as your document's title. Turn off **Use Document Name as Output Filename** to start with the name you last used.

An option you can't use with the chosen standard or version is greyed, and says why.

## Presets

Picking a preset fills in the other settings. After you change one, the preset's name is followed by **(modified)** until you change it back.

| Preset              | Standard | Color and grayscale images        | Monochrome images | Crop marks | Bleed marks |
|---------------------|----------|-----------------------------------|-------------------|------------|-------------|
| Desktop Printing    | None     | 300 ppi, Automatic, Maximum       | 1200 ppi          | off        | off         |
| Commercial Printing | None     | 300 ppi, Automatic, Maximum       | 1200 ppi          | on         | on          |
| Screen and Email    | None     | 100 ppi, JPEG, Low                | 300 ppi           | off        | off         |
| PDF/X-1a:2003       | PDF/X-1a:2003 | 300 ppi, Automatic, Maximum  | 1200 ppi          | on         | on          |
| PDF/X-4             | PDF/X-4  | 300 ppi, Automatic, Maximum       | 1200 ppi          | on         | on          |
| PDF/A-2b            | PDF/A-2b | 300 ppi, Automatic, Maximum       | 1200 ppi          | off        | off         |

In the image columns, the values are the resolution that images are downsampled to (**Bicubic**, for images above 1.5 times that resolution), then the compression and its quality.

Every preset except **PDF/X-1a:2003** keeps transparency live; PDF/X-1a:2003 flattens it at high resolution. DesignCraft remembers your last settings for next time, but never a password.

The list also has:

- **[Default]**: every option at its default.
- **PDF/X-3:2003**: a print exchange file made like PDF/X-1a:2003.
- **Review Copy**: a small file for people who comment on it, with bookmarks and links. Images are kept at 150 ppi (JPEG, Medium), colors are converted to sRGB, and there are no marks and no bleed, so the pages have the layout's size.

### Save your own presets

1. In **Export PDF**, set the options you want.
2. Click **New…** beside **Preset** and type a name.

A preset keeps every option except the passwords, the page range and the file names. Your presets are listed after the built-in ones.

To change a preset, click **Manage Presets…** in **General**, or choose **File > PDF Presets > Define…**. There you can make, edit, duplicate, rename and delete presets, export one to a file, import one, and set the preset that **Export PDF** starts with the first time.

### Export with a preset in one step

Choose **File > PDF Presets**, then a preset. DesignCraft asks where to save and exports every page. Hold Shift to open **Export PDF** with the preset applied instead. If the preset can't be used, **Export PDF** opens and says why.

### Use your printer's settings file

Print shops often send their PDF settings as a job-options file (`.joboptions`).

1. In **Export PDF**, open **General** and click **Load Job Options…**.
2. Choose the file. It becomes a preset with the file's name, or the nearest one a preset can have.
3. Read the message: it names what DesignCraft couldn't use. The whole list is in the preset's description, which **File > PDF Presets > Define…** shows.

DesignCraft never takes passwords from such a file, and doesn't write job-options files. If the file names a color profile you don't have, load the profile or choose another **Destination** before you export.

### Keep the settings with a document

Turn on **Keep these settings with the document** in **General** and export. The next time you open **Export PDF** for that document, it starts with them, listed as **Current Document Settings**.

## Check before you export

**Summary** starts with **Check Before Export**. It lists what to fix, and what to know, for the use your settings fit: **Print**, **Screen** or **Review**. Choose another use under **Check For**. The section's name shows how many items are to be fixed: **Summary (3 to fix)**.

- **Every use**: images whose linked file is missing, and options that the export would refuse.
- **Print**: linked images that changed after you placed them, bleed that the document doesn't have, and options without effect.
- **Screen**: images with more resolution than a screen shows, bookmarks and links, passwords, and spot colors. **Estimate Size** makes the file in memory and says about how large it will be.
- **Review**: permissions that stop reviewers from commenting, and page ranges or spreads that keep comments from finding their page.

Many items have a button that fixes them or opens the place to do it. **Export PDF** shows again when you close what it opened.

The list stops no export. A file with missing images is still written: DesignCraft draws an image's preview in its place, or leaves it out when it has none, and warns you for each page. Before the export it asks once, and **Find Missing Links…** there takes you to the missing files.

## Separate files

**Create Separate PDF Files** writes one file per page, or per spread. Each name is the one you give, then the page number: `Report_03.pdf`. With a **Custom** suffix your text takes the place of the `_`.

## When a file doesn't meet its standard

With **Ask when a file doesn't meet the standard** on, DesignCraft lists the problems before it writes the file. **Cancel Export** writes nothing. **Create Non-Compliant File** writes it anyway.

PDF/X-1a and PDF/X-3 files hold only CMYK, gray and spot colors: RGB colors are converted.

## Protect a file with a password

Passwords need **Standard** set to **None** and PDF 1.6 or later.

1. In **Security**, turn on **Require a password to open the document**, **Restrict printing, editing and other tasks**, or both, and type a password for each. The two must differ.
2. For the second one, choose what a reader may still do.
3. Click **Export**, and type each password again.

If you choose a standard or an earlier version afterwards, the passwords are removed.

## Pages larger than 200 inches

A PDF page can't be larger than 200 × 200 in, with its bleed and marks. **General** names the page that is. Turn on **Crop to 200 in** to cut it, or make the page smaller.

### Flatten transparency

In **Advanced**, **Transparency Flattener** chooses how transparent artwork becomes opaque in the PDF. **None** keeps transparency live, except in PDF 1.3, PDF/X-1a and PDF/X-3 files, which have no transparency and are flattened at high resolution. The built-in presets are **[Low Resolution]**, **[Medium Resolution]** and **[High Resolution]**; your own presets are listed after them. **Custom…** sets the options for this export only. **Print** has the same list under **Output**.

To make a preset, choose **Edit > Transparency Flattener Presets…** and click **New…**. A new preset starts from the one selected in the list. **Set as Default** makes a preset the one that Export PDF and Print start with; Export PDF keeps the flattener you last exported with.

A spread can differ from the rest of the document. In the Pages panel, right-click one of its pages and choose **Spread Flattening**: **None (Ignore Transparency)** exports its objects as if they were opaque, and **Custom…** gives it flattener settings of its own. To use the preset for every spread again without changing them, turn on **Ignore Spread Overrides** when you export or print.

Where transparent artwork overlaps spot colors, flattening keeps the spot inks if it can. Turn on **Convert spot color overlaps to process** to convert the overlapping areas to CMYK instead.

To see what flattening will change before you export, open **Window > Output > Flattener Preview** and pick a **Highlight**.

## Other exports

The **File** menu also has **Export Page as PNG…** (Ctrl+E), **Export IDML…**, **Export EPUB…**, **Export EPUB (Fixed Layout)…**, **Export PDF (Interactive)…**, **Export HTML…**, **Export XML…**, **Export Text…** and **Print Booklet…**.
