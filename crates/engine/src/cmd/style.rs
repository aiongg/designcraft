//! Paragraph / character styles and swatches.

use std::collections::HashMap;

use designcraft_color::{Swatch, SwatchValue};
use designcraft_doc::inks::{InkType, TrapSlot, move_in_trap_sequence, trap_sequence};
use designcraft_doc::{CharAttrs, CharacterStyle, Effects, Item, ObjectStyle, ParaAttrs, ParagraphStyle, Styles};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, has_text_or_frames, has_text_or_selection, ok, str_param};
use crate::{Result, Session};

mod color;
pub(crate) mod copies;
pub(crate) mod delete;
mod groups;
pub(crate) mod kinds;
mod object;
mod paragraph;
pub(crate) mod refs;
mod save;
pub(crate) mod shortcut;
mod sort;
pub(crate) mod swatch_list;
mod swatches;

pub(crate) use color::{ScreenColor, check_text_nesting, color_swatch, gradient_param, gradient_swatch_of, sampled_color};
use color::{apply_color, apply_gradient, sample_color};
pub(crate) use object::follow_style as follow_object_style;
use object::{apply_object, clear_object_overrides, create_object, delete_object, duplicate_object, edit_object};
use paragraph::{apply_char, apply_para, create_char, create_para, delete_char, delete_para, edit_char, edit_para, export_tag_key, redefine};
pub(crate) use paragraph::{apply_char_style, apply_para_style, check_grep_styles, grep_style_warnings};
use save::save_styles;
pub(crate) use shortcut::drop_adopted_taken as drop_adopted_taken_shortcuts;
pub(crate) use shortcut::drop_taken as drop_taken_shortcuts;
pub(crate) use swatch_list::{Brought, SwatchHere, bring_swatch};
use swatches::{add_to_swatches, create_swatch, load_swatches, new_swatch, save_swatches, swatch_options};
pub use swatches::{parse_color, read_color};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "style.compositeFont.list", "List Composite Fonts", [], None, "{} → composite font definitions", has_doc, |s, _| {
            serde_json::to_value(&s.doc()?.doc.styles.composite_fonts).map_err(|e| bad("style.compositeFont.list", e.to_string()))
        }),
        cmd!(
            "style.compositeFont.set",
            "Set Composite Font",
            [],
            None,
            "{name, entries: [{name?, characters?, family, style?, relativeSize?, horizontalScale?, verticalScale?, baselineShift?, scaleOption?}]} — replaces a composite font definition; empty characters selects the base entry",
            has_doc,
            |s, p| {
                let f: designcraft_doc::cjk::CompositeFont =
                    serde_json::from_value(p.clone()).map_err(|e| bad("style.compositeFont.set", e.to_string()))?;
                if f.name.trim().is_empty()
                    || f.entries.is_empty()
                    || f.entries.len() > 1024
                    || !f.entries.iter().any(|e| e.characters.is_empty())
                    || f.entries.iter().any(|e| {
                        e.family.trim().is_empty()
                            || ![e.relative_size, e.horizontal_scale, e.vertical_scale].iter().all(|v| v.is_finite() && *v > 0.0 && *v <= 100.0)
                            || !e.baseline_shift.is_finite()
                            || e.baseline_shift.abs() > 100.0
                    })
                {
                    return Err(bad("style.compositeFont.set", "invalid name, base entry, font, scale or baseline shift"));
                }
                s.edit(|d, _| {
                    let fonts = &mut d.styles_mut().composite_fonts;
                    if let Some(old) = fonts.iter_mut().find(|old| old.name == f.name) {
                        *old = f.clone();
                    } else {
                        fonts.push(f.clone());
                    }
                    Ok(json!({"name": f.name}))
                })
            }
        ),
        cmd!(
            "style.exportTag",
            "Export Tagging",
            [],
            None,
            "{style, character?: bool, tag?: p|h1…h6|blockquote|pre|li|… (span|em|strong|code|sup|sub… for characters; \"\" = automatic), class?, split?: bool (paragraphs: Split Document, EPUB only)} → the tagging",
            has_doc,
            |s, p| {
                let name = str_param(p, "style").ok_or_else(|| bad("style.exportTag", "`style` required"))?.to_string();
                let character = p.get("character").and_then(Value::as_bool).unwrap_or(false);
                let exists = if character { s.doc()?.doc.styles.char_style(&name).is_some() } else { s.doc()?.doc.styles.para(&name).is_some() };
                if !exists {
                    return Err(bad("style.exportTag", format!("no style `{name}`")));
                }
                let key = export_tag_key(!character, &name);
                let (tag, class) = (str_param(p, "tag").map(str::to_string), str_param(p, "class").map(str::to_string));
                let split = p.get("split").and_then(Value::as_bool);
                if character && split == Some(true) {
                    return Err(bad("style.exportTag", "`split` is for paragraph styles"));
                }
                s.edit(|d, _| {
                    let st = d.styles_mut();
                    let e = st.export_tags.entry(key.clone()).or_default();
                    if let Some(t) = tag.clone() {
                        e.tag = t;
                    }
                    if let Some(c) = class.clone() {
                        e.class = c;
                    }
                    if let Some(v) = split {
                        e.split = v;
                    }
                    let out = serde_json::to_value(&*e).unwrap_or_default();
                    if *e == designcraft_doc::ExportTag::default() {
                        st.export_tags.remove(&key);
                    }
                    Ok(out)
                })
            }
        ),
        cmd!("style.paragraph.apply", "Apply Paragraph Style", [], None, "{name, clearOverrides?: bool}", has_text_or_frames, apply_para),
        cmd!(
            "style.character.apply",
            "Apply Character Style",
            [],
            None,
            "{name, clearOverrides?: bool} — with a text selection or frames, applies the style; with only a caret, no edit is made: the style is kept for the next typed text",
            has_text_or_frames,
            apply_char
        ),
        cmd!(
            "style.paragraph.redefine",
            "Redefine Paragraph Style",
            [],
            None,
            "{name?} — incorporate the first selected paragraph/character's local formatting into its paragraph style; retain character styles; one undo step",
            has_text_or_frames,
            |s, p| redefine(s, p, true)
        ),
        cmd!(
            "style.character.redefine",
            "Redefine Character Style",
            [],
            None,
            "{name?} — incorporate the first selected character's local formatting into its character style without capturing paragraph attributes; one undo step",
            has_text_or_frames,
            |s, p| redefine(s, p, false)
        ),
        cmd!(
            "style.paragraph.create",
            "New Paragraph Style…",
            [],
            None,
            "{name, basedOn?, nextStyle?, para?: {paragraph attributes, as type.para names them: align, leftIndent, firstLineIndent, spaceBefore, spaceAfter, ignoreOpticalMargin, …; startAt?: null = continue numbering; grepStyles?: [{style, pattern}]: a pattern that can't compile is an error}, chars?: {character attributes, as type.char names them: fontFamily, fontStyle, size, leading, tracking, fill, …}, fromSelection?: bool, shortcut?: chord text such as \"Cmd+Alt+1\" (Cmd is Ctrl off macOS; needs Cmd or Ctrl, or a function key; a chord that edits text, such as Ctrl+K or Cmd+Left, is refused; a key the keymap can't read is refused, and so is a chord another style holds, Cmd and Ctrl counting as one; a chord the app uses runs the app's command, not the style: Cmd+Alt+Shift+1 to 7 show plates in Separations Preview; \"\" clears)}",
            has_doc,
            create_para
        ),
        cmd!(
            "style.paragraph.edit",
            "Paragraph Style Options…",
            [],
            None,
            "{name, rename?, basedOn?, nextStyle?: style | null ([Same style]), resetToBase?: bool (Reset To Base: the style sets nothing of its own; `para`/`chars` then apply over its Based On), para?: {paragraph attributes, as type.para names them: align, leftIndent, spaceBefore, ignoreOpticalMargin, …; ruleAbove?/ruleBelow?: {on, weight, color, tint, columnWidth, offset, leftIndent, rightIndent, type, gapColor, gapTint, keepInFrame, overprint, gapOverprint}, only the named rule fields change; startAt?: null = continue numbering; kinsoku?: set | null (default rules); a grepStyles pattern that can't compile is an error}, chars?: {character attributes, as type.char names them: fontFamily, fontStyle, size, leading, tracking, fill, …}, shortcut?: chord text such as \"Cmd+Alt+1\" (Cmd is Ctrl off macOS; needs Cmd or Ctrl, or a function key; a chord that edits text, such as Ctrl+K or Cmd+Left, is refused; a key the keymap can't read is refused, and so is a chord another style holds, Cmd and Ctrl counting as one; a chord the app uses runs the app's command, not the style: Cmd+Alt+Shift+1 to 7 show plates in Separations Preview; \"\" clears)}",
            has_doc,
            edit_para
        ),
        cmd!(
            "style.paragraph.delete",
            "Delete Paragraph Style",
            [],
            None,
            "{name, replaceWith?, preserveFormatting?: bool (default true; applies with [No Paragraph Style]: the text keeps its look as local formatting, and the styles based on it keep theirs)} → null, or {warnings: [text], lostLook} (as style.delete gives them) when a table of contents' format named it",
            has_doc,
            delete_para
        ),
        cmd!(
            "style.character.create",
            "New Character Style…",
            [],
            None,
            "{name, basedOn?: style | \"[None]\", chars?: {character attributes, as type.char names them: fontFamily, fontStyle, size, leading, tracking, fill, …}, fromSelection?: bool (default false), shortcut?: chord text such as \"Cmd+Alt+1\" (Cmd is Ctrl off macOS; needs Cmd or Ctrl, or a function key; a chord that edits text, such as Ctrl+K or Cmd+Left, is refused; a key the keymap can't read is refused, and so is a chord another style holds, Cmd and Ctrl counting as one; a chord the app uses runs the app's command, not the style: Cmd+Alt+Shift+1 to 7 show plates in Separations Preview; \"\" clears)} — if true, capture the first selected character's style/local overrides (caret: typing format), then overlay chars (null unsets); only explicit fill names are validated; paragraph formatting stays inherited; no text target: chars only → {name} (made unique)",
            has_doc,
            create_char
        ),
        cmd!(
            "style.character.edit",
            "Character Style Options…",
            [],
            None,
            "{name, rename?, basedOn?: style | \"[None]\" | null, chars?: {character attribute (as type.char names them: fontFamily, fontStyle, size, …): value | null (no longer set)}, shortcut?: chord text such as \"Cmd+Alt+1\" (Cmd is Ctrl off macOS; needs Cmd or Ctrl, or a function key; a chord that edits text, such as Ctrl+K or Cmd+Left, is refused; a key the keymap can't read is refused, and so is a chord another style holds, Cmd and Ctrl counting as one; a chord the app uses runs the app's command, not the style: Cmd+Alt+Shift+1 to 7 show plates in Separations Preview; \"\" clears)} — renaming updates every use",
            has_doc,
            edit_char
        ),
        cmd!(
            "style.character.delete",
            "Delete Character Style",
            [],
            None,
            "{name, replaceWith?, preserveFormatting?: bool (default true; applies with [None]: the text and the styles based on it keep their look)} → null, or {warnings: [text], lostLook} (as style.delete gives them) naming the drop cap, nested, nested line, GREP, bullet and number settings, the footnote reference style and custom marks, and the TOC entries that named it and take [None] as it is",
            has_doc,
            delete_char
        ),
        cmd!(query "style.list", "List Styles", [], None, "{} → {paragraph, character, object, cell, table: style names; shortcuts: {paragraph, character, cell, table: {style name: chord}}, defaultTable: the table style new tables take; groups: {paragraph, character, object, cell, table: [group paths in tree order]}; defaults: {paragraph, character}: the styles new text takes}", has_doc, groups::list),
        cmd!(
            "style.sort",
            "Sort By Name",
            [],
            None,
            "{kind: paragraph|character|object|cell|table} — orders the list by name, case-insensitive (ties by byte order); built-in styles ([…]) stay first in their order, then ungrouped styles, then each group's styles among themselves; nothing changes when already sorted → {order: [names]}",
            has_doc,
            sort::sort
        ),
        cmd!(
            "style.object.apply",
            "Apply Object Style",
            [],
            None,
            "{name, ids?} — sets the style's fill, stroke, corners, effects and text frame General options on the items, and its paragraph styles on their text; records nothing when the items already have them",
            super::has_selection,
            apply_object
        ),
        cmd!(
            "style.object.create",
            "New Object Style…",
            [],
            None,
            "{name, fromSelection?: true (fill, stroke, corners, effects and text frame options of the first selected item), fill?: swatch | {swatch?, tint?, overprint?: bool}, stroke?: {swatch?, weight?, tint?, type?, overprint?: bool, gapOverprint?: bool, …} (swatches must exist; tint and gapTint 0–1; unknown fill, stroke and stroke type keys are refused), corners?: {shape?, size?} | {corners: [{shape, size}] ×4}, paragraphStyle?: a paragraph style (null: none; the text of a frame the style is applied to takes it), applyNextStyle?: bool (each paragraph after the first takes the Next Style of the one before), textFrame?: {columns? (1–40), columnsKind?, gutter?, columnWidth?, balanceColumns?, inset?: [top, left, bottom, right] | one number for all four, verticalJustification?: top|center|bottom|justify, vjParagraphSpacingLimit?, ignoreWrap?} | null (Text Frame General Options, named as `document.inspect` names text frame options; lengths 0–15552 pt; other keys are refused; a frame keeps its baseline, auto-size and column rule settings; null: the style sets none), effects?: {dropShadow?, feather?, innerShadow?, outerGlow?, innerGlow?, bevel?, satin?, gradientFeather?, directionalFeather?}, dropShadow?: {on?, color?, opacity? (0–1), angle?, globalLight?, distance?, size?, spread?}, feather?: width, innerShadow?, outerGlow?, innerGlow?, bevel?, satin?, gradientFeather?, directionalFeather?} → {name} (made unique)",
            has_doc,
            create_object
        ),
        cmd!(
            "style.object.edit",
            "Object Style Options…",
            [],
            None,
            "{name, rename?: new name (every use follows), fill?: swatch | {swatch?, tint?, overprint?: bool} | null, stroke?: {swatch?, weight?, tint?, type?, overprint?: bool, gapOverprint?: bool, …} | null (swatches must exist; tint and gapTint 0–1; unknown fill, stroke and stroke type keys are refused), corners?: {shape?: none|rounded|inverseRounded|inset|bevel|fancy, size?} | {corners: [{shape, size}] ×4} | null (null: the style no longer sets it; items keep theirs), paragraphStyle?: a paragraph style (null: none; the text of a frame the style is applied to takes it), applyNextStyle?: bool (each paragraph after the first takes the Next Style of the one before), textFrame?: {columns? (1–40), columnsKind?, gutter?, columnWidth?, balanceColumns?, inset?: [top, left, bottom, right] | one number for all four, verticalJustification?: top|center|bottom|justify, vjParagraphSpacingLimit?, ignoreWrap?} | null (Text Frame General Options, named as `document.inspect` names text frame options; lengths 0–15552 pt; other keys are refused; a frame keeps its baseline, auto-size and column rule settings; null: the style sets none), effects?: {…} | null (the style no longer sets effects), dropShadow?, feather?, innerShadow?, outerGlow?, innerGlow?, bevel?, satin?, gradientFeather?, directionalFeather?} — effect objects merge field by field into the style's effects (fields as in `document.inspect` item effects); values that aren't finite numbers are refused, the others clamped (opacities 0–1, sizes and distances ≥ 0); items using the style whose effects (fill, stroke, corners) match the style's (an item's defaults, when the style set none) take the new ones, items with their own keep them; the text of frames still in the old paragraph styles takes the new ones → {name, updated, restyled}",
            has_doc,
            edit_object
        ),
        cmd!(
            "style.object.delete",
            "Delete Object Style…",
            [],
            None,
            "{name, replaceWith?: an object style (default [None]: items keep their look and have no style; otherwise they take the style's settings), preserveFormatting?: true (false is not available yet)} — built-in styles (names in [brackets]) can't be deleted; styles based on it take its own base style; a default frame style naming it falls back to the replacement (or the built-in default for [None]) → {name, replacedWith, restyled}",
            has_doc,
            delete_object
        ),
        cmd!(
            "style.object.duplicate",
            "Duplicate Object Style",
            [],
            None,
            "{name, to?: the copy's name (default \"<name> copy\", made unique; not a [built-in] name)} — [None] can't be duplicated → {name}",
            has_doc,
            duplicate_object
        ),
        cmd!(
            "style.object.clearOverrides",
            "Clear Object Style Overrides",
            [],
            None,
            "{ids?} — each item takes its object style's fill, stroke, effects and text frame options again, and a text frame's story its paragraph style → {changed}",
            super::has_selection,
            clear_object_overrides
        ),
        cmd!(
            "swatch.create",
            "New Color Swatch…",
            [],
            None,
            "{name?, color: \"#rrggbb\"|{c,m,y,k}(0..100)|[r,g,b](0..255)|{model: rgb|cmyk|gray, …}(0..1)|{model: lab|hsb, …} (as object.color), spot?: bool} | {name? (\"New Gradient Swatch\"), gradient: {kind?: linear|radial, stops: [{location: 0–100, swatch?: a colour swatch's name | color?, opacity?: 0–100, midpoint?: 13–87}]}} → {name}",
            has_doc,
            create_swatch
        ),
        cmd!(
            "swatch.new",
            "New Swatch",
            [],
            None,
            "{swatch?: name, target?: fill|stroke} → {name} — the Swatches panel's New Swatch: `swatch` (default: the selection's fill or stroke) as a new swatch. An unnamed colour or gradient becomes a named one (a gradient: \"New Gradient Swatch\"), still applied; a named swatch is duplicated as swatch.duplicate does (→ {name, names}); with nothing selected and no `swatch`, a new colour swatch",
            has_doc,
            new_swatch
        ),
        cmd!(
            "object.gradient",
            "Gradient",
            [],
            None,
            "{kind?: linear|radial, stops?: [{location: 0–100, color: \"#rrggbb\"|{c,m,y,k}(0..100)|[r,g,b](0..255)|{model: rgb|cmyk|gray, …}(0..1) | swatch: a color swatch's name (as dropped on the Gradient panel: its color on screen, its inks in print), from?: the open document `swatch` is in (as object.applyPaint's), opacity?: 0–100, midpoint?: 13–87}], reverse?: bool, angle?: degrees, from?: [x,y], to?: [x,y] (spread coords: the Gradient Swatch tool's drag), target?: fill|stroke, cells?: bool, ids?} → {swatch, kind, stops: [{location, color, swatch?, opacity, midpoint}], cells?} — edits the fill's (or the stroke's) gradient (an unnamed gradient unless it equals a gradient swatch); `cells`: the selected table cells' fill (the first cell's gradient is edited; each cell gets the swatch at full tint and `angle` when given; no from/to, fill only)",
            |s| if s.active().is_some_and(|d| d.selection.cells.is_some() || d.selection.anchored.is_some()) {
                super::has_doc(s)
            } else {
                super::has_selection(s)
            },
            apply_gradient
        ),
        cmd!(
            "style.group",
            "Move to Group",
            [],
            None,
            "{kind?: paragraph|character|object|cell|table (default paragraph), names?: [style names], groups?: [group paths] (each moves with its styles and subgroups), group: \"Heads\" | \"Heads/Display\" | \"\" (out of any group; one leading or trailing \"/\" is dropped), before?: a style in the target group (the moved styles go just before it in the list)} — styles are named Group/Name; every use is renamed; a leaf name taken in the target gets \" 2\"; a group the styles leave stays, empty; built-in styles can't be grouped; one bad name refuses the whole call → {renamed: {old: new}}",
            has_doc,
            groups::group
        ),
        cmd!(
            "style.group.create",
            "New Style Group",
            [],
            None,
            "{kind: paragraph|character|object|cell|table, name?: group name (default the first free \"Style Group N\"), parent?: group path (\"\" the root), names?: [style names] (moved into the new group)} → {group, renamed: {old: new}}",
            has_doc,
            groups::create
        ),
        cmd!(
            "style.group.rename",
            "Rename Style Group",
            [],
            None,
            "{kind: paragraph|character|object|cell|table, group: path, to: the new last level} — every style and stored group under it is renamed → {group: new path, renamed: {old: new}}",
            has_doc,
            groups::rename
        ),
        cmd!(
            "style.setDefault",
            "Set Default Style",
            [],
            None,
            "{kind: paragraph|character, name} — the default style for new text, as `style.list` reports it (the character default is stored and listed, but new text doesn't take it yet); [No Paragraph Style] is refused → {name}",
            has_doc,
            groups::set_default
        ),
        cmd!(
            "style.duplicate",
            "Duplicate Style",
            [],
            None,
            "{kind, name? | names?: [style] | group?, to?: the copy's name or the group copy's path (default \"<leaf> copy\" beside the original, made unique; a missing group in it is created; not with names)} — [No Paragraph Style] and paragraph/character/object [None] can't be duplicated; a copy keeps the based-on, has no shortcut, takes the Export Tagging → {name} | {names: {old: new}} | {group, names: {old: new}}",
            has_doc,
            copies::duplicate
        ),
        cmd!(
            "style.copyToGroup",
            "Copy To Group",
            [],
            None,
            "{kind, names?: [style], groups?: [group], group: path (\"\" the root)} — copies have no link to the originals; a copied group arrives as a subgroup keeping its name; based-on and next style between styles copied together point at the copies; taken names get \" 2\"; all or nothing → {copied: {old: new}, groups: {old: new}}",
            has_doc,
            copies::copy_to_group
        ),
        cmd!(
            "style.delete",
            "Delete Style",
            [],
            None,
            "{kind, name? | names?: [style], replaceWith?: a style (default [Basic Paragraph] for paragraph, [Basic Table] for table, else [None]), preserveFormatting?: bool (default true; with [No Paragraph Style] / [None] / [Basic Table] as replacement, text keeps its look as local formatting, the text styles based on a deleted one keep theirs, and cells and tables keep the style's settings; false is refused for object styles)} — all or nothing; built-ins can't be deleted; a deleted style can't replace another → {deleted: [names], replacedWith: {name: replacement}, warnings?: [text], lostLook?: [{style, replacedWith, paragraphStyles: [names], paragraphSettings: count, footnoteReference: bool, footnoteMarks: bool, toc: bool}]} (what Preserve Formatting couldn't keep: the settings that hold only a deleted style's name; warnings in English, lostLook as data)",
            has_doc,
            delete::delete
        ),
        cmd!(
            "style.group.delete",
            "Delete Style Group",
            [],
            None,
            "{kind, group, replaceWith?, replace?: {style: replacement}, preserveFormatting?: bool, preserve?: {style: bool}} — deletes every style in the group and its subgroups, each as style.delete does (replace[name], else replaceWith, else the default; preserve[name], else preserveFormatting), and every stored group under it; a replacement inside the group is refused → {deleted, replacedWith, warnings?, lostLook?}",
            has_doc,
            delete::delete_group
        ),
        cmd!(
            noundo "style.save",
            "Save Styles…",
            [],
            None,
            "{path?, kinds?: [kind] (default all five), names?: {kind: [name]} (the kinds it names save only those styles, with the kind's built-ins; a kind not in `kinds` is refused)} — a .designcraft file with one empty page holding the chosen styles and everything they need, as Load Styles brings it: based-on chains, next styles, the character styles paragraph styles name, region cell styles, the paragraph styles of cell and object styles, swatches, numbered lists, composite fonts, mojikumi tables, export tags and their groups; `style.load` reads it → {path, styles: how many styles of those kinds it holds} or {base64}",
            has_doc,
            save_styles
        ),
        cmd!(
            "swatch.load",
            "Load Swatches…",
            [],
            None,
            "{path?|base64?, replace?: bool} — colour swatches from a swatch exchange (.ase) file; a name the file repeats gets a number (\"Red 2\") and an unnamed color is named by its value; names already in the document are kept unless `replace` → {added, replaced}",
            has_doc,
            load_swatches
        ),
        cmd!(
            noundo "swatch.save",
            "Save Swatches for Exchange…",
            [],
            None,
            "{path?, names?: [swatch names] (default: all colour swatches)} → {base64} or writes `path` (.ase)",
            has_doc,
            save_swatches
        ),
        cmd!(
            "object.color",
            "Apply Color",
            [],
            None,
            "{color: \"#rrggbb\"|{c,m,y,k}(0..100)|[r,g,b](0..255)|{model: rgb|cmyk|gray, r,g,b|c,m,y,k|k}(0..1)|{model: lab, l: 0–100, a, b: -128–127}|{model: hsb, h: 0–360, s, b: 0–1}, target?: fill|stroke, text?: bool, cells?: bool, edges? (as table.setCell stroke edges), ids?, anchored?: {story, index}, content?: bool} — an unnamed colour (not in the Swatches panel until Add to Swatches) on the selection (with nothing selected, the colour of new shapes); `text`: on the selected text, or the text of the selected frames (Formatting Affects Text); `cells`: with table cells selected, the cells' fill (target fill) or the chosen edges' stroke colour; `anchored` and `content`: as object.fill",
            has_doc,
            apply_color
        ),
        cmd!(
            "color.sample",
            "Sample Color (Eyedropper)",
            [],
            None,
            "{at: [x,y] (spread coords), spread?, target?: fill|stroke, ids?, matchFrom?: id} → {color: \"#rrggbb\", swatch, from: graphic id} — the Eyedropper on a placed graphic (raster image, SVG or PDF): the colour the page shows at the point as the canvas draws it in Normal view (an unnamed colour; Preview mode and Proof Colors are not followed, so non-printing objects over the graphic are sampled too) fills the selected text, else the selected objects. With no opaque graphic pixel there, `matchFrom` gives the object whose attributes apply instead (object.matchAttributes)",
            has_text_or_selection,
            sample_color
        ),
        cmd!(
            "swatch.addToSwatches",
            "Add to Swatches",
            [],
            None,
            "{swatch?: name (default: the selection's fill), target?: fill|stroke, name?: new name} — makes an unnamed colour a swatch",
            has_doc,
            add_to_swatches
        ),
        cmd!(
            "swatch.options",
            "Swatch Options…",
            [],
            None,
            "{name, to?: new name, nameWithValue?: bool, color?: \"#rrggbb\"|{c,m,y,k}(0..100)|[r,g,b]|{gray}(0..100)|{model: …} (as object.color), spot?: bool, tint?: 0–1 (tint swatches), base?: colour swatch (tint swatches), overprint?: bool (spot colours: every paint in the swatch, in a tint of it or in a gradient of such swatches overprints what is beneath it, whatever its own overprint attribute says)} → {name, overprint} — every use follows a rename; [None], [Registration], [Black] and [Paper] keep their names",
            has_doc,
            swatch_options
        ),
        cmd!(
            query "ink.list",
            "Ink Manager",
            [],
            None,
            "{} → {allToProcess, disableAliases, useLabForSpots, inks: [{name, kind: process|spot|other, spot: bool, print: bool, neutralDensity: number|null, defaultNeutralDensity: number|null, plate: ink|null (null: prints as process), process: bool (prints as process), alias? (one output can follow), aliasEnd? (the ink its alias chain ends at, converted or not, when not itself; absent while aliases aren't used), toProcess: bool, inkType, defaultInkType: normal|transparent|opaque|opaqueIgnore, sequence: number|null (its number in the trapping sequence, from 1; null: no plate of its own), storedSequence: number|null (what the sequence sorts it by once moved; null: its place in this list), angle, defaultAngle: degrees, frequency: lines per inch|null (null: the output device screens it), duplicates: [{name, reason: sameName|sameColor}], moreDuplicates: number}]} — every ink: the process inks, the spot swatches in Swatches panel order, then other inks with settings (a placed graphic's spot inks); `duplicates`: spot inks printing the same ink on plates of their own, at most 8, with `moreDuplicates` counting the rest",
            has_doc,
            |s, _| Ok(ink_list_json(&s.doc()?.doc))
        ),
        cmd!(
            on_document_change(|_, _| None)
            "ink.options",
            "Ink Manager",
            [],
            None,
            "{allToProcess?: bool, disableAliases?: bool, useLabForSpots?: bool, ink?: name, print?: bool, neutralDensity?: number|null, toProcess?: bool, alias?: spot swatch or process ink|null, type?: normal|transparent|opaque|opaqueIgnore|null, sequence?: number|null, angle?: number|null, frequency?: number|null, inks?: [{ink, print?, neutralDensity?, toProcess?, alias?, type?, sequence?, angle?, frequency?}]} — output settings per ink, as one undo step: `print` (the Ink Manager's print setting: whether file.print with colorMode separations makes the ink's plate, unless the job says otherwise; composite PDF and Separations Preview still show it), `neutralDensity` (0.001–10, three decimals), `type` (how trapping treats the ink), `sequence` (its number in the trapping sequence, 1 to the number of inks with plates of their own; the others move along), `angle` (degrees, kept within one turn) and `frequency` (10–400 lines per inch; null: the output device screens the ink), which printed separations use unless the job sets its own, for a process ink (any case), a spot swatch or another colorant name of 1–127 bytes; null: the default; `toProcess` and `alias` (Ink Alias) for a spot swatch. Type, sequence and density matter only to separations printed with traps. `allToProcess` and `disableAliases` leave the aliases stored and unused; `useLabForSpots`: Overprint Preview and plate composites show Lab spots by their Lab values, not their CMYK equivalents. `ink` or `inks`, not both; the entries of `inks` count as one change, of a setting given twice for an ink the last counts, and nothing changes when any is refused. A call that changes nothing makes no undo step",
            has_doc,
            ink_options
        ),
        cmd!(
            "swatch.newColorGroup",
            "New Color Group",
            [],
            None,
            "{name?, swatches?: [names]} — a Swatches panel folder (the swatches move into it) → {name}",
            has_doc,
            |s, p| {
                let names: Vec<String> = p
                    .get("swatches")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let want = str_param(p, "name").map(str::to_string);
                s.edit(|d, _| {
                    for n in &names {
                        if d.swatch(n).is_none_or(|w| w.locked) {
                            return Err(bad("swatch.newColorGroup", format!("`{n}` can't go in a group")));
                        }
                    }
                    let taken = |n: &str| d.color_groups.iter().any(|g| g.name == n);
                    let name = match want {
                        Some(n) if taken(&n) => return Err(bad("swatch.newColorGroup", format!("a group named `{n}` exists"))),
                        Some(n) => n,
                        None => (1..=d.color_groups.len() + 1)
                            .map(|i| format!("Color Group {i}"))
                            .find(|n| !taken(n))
                            .ok_or_else(|| bad("swatch.newColorGroup", "no free group name"))?,
                    };
                    for g in &mut d.color_groups {
                        g.swatches.retain(|w| !names.contains(w));
                    }
                    d.color_groups.push(designcraft_doc::ColorGroup { name: name.clone(), swatches: names });
                    Ok(json!({"name": name}))
                })
            }
        ),
        cmd!("swatch.ungroupColorGroup", "Ungroup Color Group", [], None, "{name} — its swatches go back to the top level", has_doc, |s, p| {
            let name = str_param(p, "name").unwrap_or("").to_string();
            s.edit(|d, _| {
                let n = d.color_groups.len();
                d.color_groups.retain(|g| g.name != name);
                if d.color_groups.len() == n {
                    return Err(bad("swatch.ungroupColorGroup", format!("no color group `{name}`")));
                }
                ok()
            })
        }),
        cmd!("swatch.renameColorGroup", "Color Group Options", [], None, "{name, to}", has_doc, |s, p| {
            let (name, to) = (str_param(p, "name").unwrap_or("").to_string(), str_param(p, "to").unwrap_or("").trim().to_string());
            s.edit(|d, _| {
                if to.is_empty() || d.color_groups.iter().any(|g| g.name == to) {
                    return Err(bad("swatch.renameColorGroup", format!("can't rename to `{to}`")));
                }
                let g = d
                    .color_groups
                    .iter_mut()
                    .find(|g| g.name == name)
                    .ok_or_else(|| bad("swatch.renameColorGroup", format!("no color group `{name}`")))?;
                g.name = to;
                ok()
            })
        }),
    ]
}

fn is_spot_swatch(w: &Swatch) -> bool {
    matches!(w.value, SwatchValue::Color { color_type: designcraft_color::swatch::ColorType::Spot, .. })
}

pub(super) fn ink_list_json(d: &designcraft_doc::Document) -> Value {
    use designcraft_pdf::inks::{DuplicateReason, InkKind};
    let set = designcraft_pdf::inks::ink_set(d);
    let inks: Vec<Value> = designcraft_pdf::inks::ink_list(d)
        .into_iter()
        .map(|i| {
            let kind = match i.kind {
                InkKind::Process(_) => "process",
                InkKind::Spot => "spot",
                InkKind::Other => "other",
            };
            let duplicates: Vec<Value> = i
                .duplicates
                .iter()
                .map(|x| {
                    let reason = match x.reason {
                        DuplicateReason::SameName => "sameName",
                        DuplicateReason::SameColor => "sameColor",
                    };
                    json!({"name": x.name, "reason": reason})
                })
                .collect();
            let mut v = json!({
                "name": i.name,
                "kind": kind,
                "spot": !matches!(i.kind, InkKind::Process(_)),
                "print": i.print,
                "neutralDensity": i.neutral_density.map(thousandths),
                "defaultNeutralDensity": i.default_neutral_density.map(thousandths),
                "process": i.plate.is_none() || matches!(i.kind, InkKind::Process(_)),
                "plate": i.plate,
                "toProcess": i.to_process,
                "inkType": i.ink_type.key(),
                "defaultInkType": i.default_ink_type.key(),
                "sequence": i.sequence,
                "storedSequence": i.stored_sequence,
                "angle": thousandths(i.angle),
                "defaultAngle": thousandths(i.default_angle),
                "frequency": i.frequency.map(thousandths),
                "duplicates": duplicates,
                "moreDuplicates": i.more_duplicates,
            });
            let end = matches!(i.kind, InkKind::Spot).then(|| designcraft_pdf::inks::spot_output(d, &set, &i.name).0).filter(|end| *end != i.name);
            if let Some(o) = v.as_object_mut() {
                if let Some(end) = end {
                    o.insert("aliasEnd".into(), json!(end));
                }
                if let Some(alias) = i.alias {
                    o.insert("alias".into(), json!(alias));
                }
            }
            v
        })
        .collect();
    json!({
        "allToProcess": d.inks.all_to_process,
        "disableAliases": d.inks.disable_aliases,
        "useLabForSpots": d.inks.use_lab_for_spots,
        "inks": inks,
    })
}

/// A setting as JSON: its three decimals, without the noise of widening the `f32`.
fn thousandths(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

/// The settings an `ink.options` entry can carry.
const INK_KEYS: [&str; 8] = ["print", "neutralDensity", "toProcess", "alias", "type", "sequence", "angle", "frequency"];

/// One ink's changes in an `ink.options` call. `None` leaves a setting as it is, `Some(None)`
/// puts it back to its default.
struct InkChange {
    ink: String,
    print: Option<bool>,
    neutral_density: Option<Option<f32>>,
    to_process: Option<bool>,
    /// `Some(None)`: no alias.
    alias: Option<Option<String>>,
    ink_type: Option<Option<InkType>>,
    /// A number the document has no such place for is refused when the change is made.
    sequence: Option<Option<u32>>,
    angle: Option<Option<f32>>,
    frequency: Option<Option<f32>>,
}

/// Reads one `ink.options` entry (`p` itself, or an element of `inks`), checking each value's
/// type and range; names are checked against the document when the change is made.
fn ink_change(p: &Value) -> Result<InkChange> {
    let err = |m: String| bad("ink.options", m);
    let ink = match p.get("ink") {
        Some(Value::String(n)) => n.clone(),
        Some(v) => return Err(err(format!("`{v}` isn't an ink name"))),
        None => return Err(err("each entry of `inks` needs `ink`".into())),
    };
    let flag = |key: &str| match p.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(err(format!("`{key}`: true or false"))),
    };
    let number = |key: &str, check: fn(f64) -> Option<f32>, wanted: &str| match p.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => v.as_f64().and_then(check).map(|v| Some(Some(v))).ok_or_else(|| err(format!("`{key}`: {wanted}"))),
    };
    let alias = match p.get("alias") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(to)) => Some(Some(to.clone())),
        Some(v) => return Err(err(format!("can't alias to `{v}`"))),
    };
    let ink_type = match p.get("type") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => {
            let ty = v.as_str().and_then(InkType::from_key);
            Some(Some(ty.ok_or_else(|| err("`type`: normal, transparent, opaque or opaqueIgnore".into()))?))
        }
    };
    let sequence = match p.get("sequence") {
        None => None,
        Some(Value::Null) => Some(None),
        // What isn't a whole number becomes 0, which the sequence refuses too, saying how far its numbers go.
        Some(v) => Some(Some(v.as_f64().filter(|n| n.fract() == 0.0 && (1.0..=65_536.0).contains(n)).map_or(0, |n| n as u32))),
    };
    Ok(InkChange {
        ink,
        print: flag("print")?,
        neutral_density: number("neutralDensity", craft_prepress::checked_neutral_density, "0.001–10, or null for the default")?,
        to_process: flag("toProcess")?,
        alias,
        ink_type,
        sequence,
        angle: number("angle", designcraft_doc::inks::checked_angle, "a number within ±1000000, or null")?,
        frequency: number("frequency", designcraft_doc::inks::checked_frequency, "10-400, or null")?,
    })
}

/// Whether `name` can carry ink settings: a process ink in any case, a spot swatch, or another
/// colorant name a PDF can hold (1–127 bytes, not `All` or `None`).
fn is_ink_name(d: &designcraft_doc::Document, name: &str) -> bool {
    designcraft_doc::process_ink_name(name).is_some()
        || d.swatch(name).is_some_and(is_spot_swatch)
        || ((1..=127).contains(&name.len()) && name != "All" && name != "None")
}

/// The ink a command calls `name`. A name output reads as a process ink (`/Cyan`, `/C#79an`) is
/// that process ink, as is a process name in another case unless a spot swatch has that name.
fn ink_called(d: &designcraft_doc::Document, name: String) -> String {
    let decoded = craft_prepress::normalize_name(&name).into_owned();
    if designcraft_doc::is_process_ink(&decoded) {
        return decoded;
    }
    match designcraft_doc::process_ink_name(&name) {
        Some(p) if !d.swatch(&name).is_some_and(is_spot_swatch) => p.to_string(),
        _ => name,
    }
}

/// Leaves each setting of an ink in the last entry that gives it, `null` included, as if the earlier ones didn't name it.
fn keep_last_values(changes: &mut [InkChange]) {
    fn claim<T>(value: &mut Option<T>, given: &mut bool) {
        if *given {
            *value = None;
        }
        *given |= value.is_some();
    }
    let mut later: HashMap<String, [bool; INK_KEYS.len()]> = HashMap::new();
    for c in changes.iter_mut().rev() {
        let [print, neutral_density, to_process, alias, ink_type, sequence, angle, frequency] = later.entry(c.ink.clone()).or_default();
        claim(&mut c.print, print);
        claim(&mut c.neutral_density, neutral_density);
        claim(&mut c.to_process, to_process);
        claim(&mut c.alias, alias);
        claim(&mut c.ink_type, ink_type);
        claim(&mut c.sequence, sequence);
        claim(&mut c.angle, angle);
        claim(&mut c.frequency, frequency);
    }
}

/// Applies the entries of one `ink.options` call to `d`. What an entry may set can depend on the
/// others (an alias one of them removes, a plate another gives back), so they go in turn by
/// setting, not by entry: conversions and aliases, then types and screens, then the trapping
/// sequence over the plates that leaves. An error leaves `d` half changed: the caller discards it.
fn apply_ink_changes(d: &mut designcraft_doc::Document, mut changes: Vec<InkChange>) -> Result<()> {
    for c in &mut changes {
        c.ink = ink_called(d, std::mem::take(&mut c.ink));
    }
    keep_last_values(&mut changes);
    if changes.iter().any(|c| c.alias.is_some()) {
        designcraft_pdf::inks::drop_alias_loops(d);
    }
    let aliases = d.inks.aliases.clone();
    for c in &changes {
        let name = &c.ink;
        if c.to_process.is_some() || c.alias.is_some() {
            // A spot swatch named as a process ink is that ink.
            if designcraft_doc::is_process_ink(name) || !d.swatch(name).is_some_and(is_spot_swatch) {
                return Err(bad("ink.options", format!("`{name}` isn't a spot ink")));
            }
        } else if !is_ink_name(d, name) {
            return Err(bad("ink.options", format!("`{name}` isn't an ink name")));
        }
        match c.to_process {
            Some(true) if !d.inks.to_process.contains(name) => d.inks.to_process.push(name.clone()),
            Some(false) => d.inks.to_process.retain(|x| x != name),
            _ => {}
        }
        if c.alias.is_some() {
            d.inks.aliases.retain(|(a, _)| a != name);
        }
    }
    for c in &mut changes {
        if let Some(Some(to)) = c.alias.take() {
            add_ink_alias(d, &c.ink, to)?;
        }
    }
    // The same aliases, given again: their order means nothing without loops.
    if d.inks.aliases.len() == aliases.len() && aliases.iter().all(|a| d.inks.aliases.contains(a)) {
        d.inks.aliases = aliases;
    }
    let needs_plate = changes.iter().any(|c| c.ink_type.is_some() || c.sequence.is_some());
    let slots = if needs_plate { designcraft_pdf::inks::trap_slots(d) } else { Vec::new() };
    for c in &changes {
        // A name not listed yet is a placed graphic's ink: it has a plate unless every spot converts.
        let own = slots.iter().find(|(n, _)| *n == c.ink).map_or(!d.inks.all_to_process, |(_, s)| s.own_plate);
        if (c.ink_type.is_some() || c.sequence.is_some()) && !own {
            return Err(bad("ink.options", format!("`{}` has no plate of its own", c.ink)));
        }
        d.inks.set(&c.ink, |s| {
            s.print = c.print.unwrap_or(s.print);
            s.neutral_density = c.neutral_density.unwrap_or(s.neutral_density);
            s.ink_type = c.ink_type.unwrap_or(s.ink_type);
            s.angle = c.angle.unwrap_or(s.angle);
            s.frequency = c.frequency.unwrap_or(s.frequency);
        });
    }
    for c in &changes {
        match c.sequence {
            Some(Some(to)) => move_ink(d, &c.ink, to)?,
            Some(None) => d.inks.set(&c.ink, |s| s.trap_sequence = None),
            None => {}
        }
    }
    Ok(())
}

/// Prints spot ink `name`, which has no alias, on the plate of ink `to`.
fn add_ink_alias(d: &mut designcraft_doc::Document, name: &str, to: String) -> Result<()> {
    let target = ink_called(d, to.clone());
    let process = designcraft_doc::is_process_ink(&target);
    if target == name || !(process || d.swatch(&target).is_some_and(is_spot_swatch)) {
        return Err(bad("ink.options", format!("can't alias to `{to}`")));
    }
    let mut set = designcraft_pdf::inks::aliased_set(d);
    if let (Some(from), Some(end)) = (set.lookup(name), set.lookup(&target))
        && !set.alias(from, end)
    {
        return Err(bad("ink.options", format!("aliasing `{name}` to `{target}` would make a loop")));
    }
    d.inks.aliases.push((name.to_string(), target));
    Ok(())
}

/// Moves ink `name` to number `to` of the trapping sequence and stores what that changes.
fn move_ink(d: &mut designcraft_doc::Document, name: &str, to: u32) -> Result<()> {
    let mut slots = designcraft_pdf::inks::trap_slots(d);
    let at = slots.iter().position(|(n, _)| n == name).unwrap_or_else(|| {
        slots.push((name.to_string(), TrapSlot { own_plate: true, stored: None }));
        slots.len() - 1
    });
    let mut moved: Vec<TrapSlot> = slots.iter().map(|(_, s)| *s).collect();
    // Already there: stored values that give the same numbers stay as they are.
    if trap_sequence(&moved)[at] == Some(to) {
        return Ok(());
    }
    if !move_in_trap_sequence(&mut moved, at, to) {
        let count = moved.iter().filter(|s| s.own_plate).count();
        return Err(bad("ink.options", format!("`sequence`: 1-{count}")));
    }
    for ((name, before), after) in slots.iter().zip(moved) {
        if after != *before {
            d.inks.set(name, |s| s.trap_sequence = after.stored);
        }
    }
    Ok(())
}

fn ink_options(s: &mut Session, p: &Value) -> Result<Value> {
    let flag = |key: &str| match p.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(bad("ink.options", format!("`{key}`: true or false"))),
    };
    let (all, disable_aliases, lab) = (flag("allToProcess")?, flag("disableAliases")?, flag("useLabForSpots")?);
    if p.get("ink").is_none()
        && let Some(key) = INK_KEYS.into_iter().find(|k| p.get(*k).is_some())
    {
        return Err(bad("ink.options", format!("`{key}` needs `ink`, or goes in each entry of `inks`")));
    }
    let changes = match (p.get("ink"), p.get("inks")) {
        (Some(_), Some(_)) => return Err(bad("ink.options", "give `ink` or `inks`, not both")),
        (Some(_), None) => vec![ink_change(p)?],
        (None, Some(Value::Array(entries))) => entries.iter().map(ink_change).collect::<Result<Vec<_>>>()?,
        (None, Some(_)) => return Err(bad("ink.options", "`inks`: a list of {ink, …} entries")),
        (None, None) => Vec::new(),
    };
    let mut d = (*s.doc()?.doc).clone();
    d.inks.all_to_process = all.unwrap_or(d.inks.all_to_process);
    d.inks.disable_aliases = disable_aliases.unwrap_or(d.inks.disable_aliases);
    d.inks.use_lab_for_spots = lab.unwrap_or(d.inks.use_lab_for_spots);
    apply_ink_changes(&mut d, changes)?;
    let inks = d.inks;
    if inks == s.doc()?.doc.inks {
        return ok();
    }
    s.edit(|d, _| {
        d.inks = inks;
        ok()
    })
}

#[cfg(test)]
mod color_tests;

#[cfg(test)]
mod ink_options_tests;

#[cfg(test)]
#[path = "text_color_tests.rs"]
mod text_color_tests;
