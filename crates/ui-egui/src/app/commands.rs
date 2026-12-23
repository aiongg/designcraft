use super::{DesignApp, UiRequest, Value, canvas, dialogs, json, menus};

impl DesignApp {
    /// Button actions a copy, duplicate or paste left out, because their targets did not come along,
    /// go to the status bar, after any status the result handling wrote. The status line was emptied
    /// before that handling ran; when it wrote nothing, `status_before` comes back.
    fn note_dropped_actions(&mut self, r: &Result<Value, String>, status_before: String) {
        let dropped = r.as_ref().ok().and_then(|v| v.get("droppedActions")).and_then(Value::as_u64).filter(|n| *n > 0);
        let written = !self.ui.status.is_empty();
        match dropped {
            Some(n) => {
                let note =
                    crate::i18n::tr(&self.ui.language, "{n} button actions left out: their targets were not copied").replace("{n}", &n.to_string());
                let status = if written { format!("{}; {note}", self.ui.status) } else { note };
                self.status(status);
            }
            None if !written => self.ui.status = status_before,
            None => {}
        }
    }

    /// THE entry point for every action (menus, shortcuts, palette, panels, control channel).
    pub fn run(&mut self, id: &str, params: Value) -> Result<Value, String> {
        // An engine command given its parameters opens nothing, whatever its label.
        let opens = menus::ui_label(id).is_some() && menus::opens_dialog(id);
        dialogs::over_open_dialog(self, opens, |app| app.run_command(id, params))
    }

    fn run_command(&mut self, id: &str, params: Value) -> Result<Value, String> {
        if let Some(r) = menus::run_ui(self, id, &params) {
            return r;
        }
        if dialogs::runs_history(id, &params) {
            dialogs::end_preview_before_history(self, id);
        }
        // Only user-initiated runs touch the system clipboard, never the control channel's.
        let system_clipboard = !self.in_control && !self.control_input_frame.load(std::sync::atomic::Ordering::Relaxed);
        let (params, dropped) = match self.paste_input(id, params, system_clipboard) {
            Ok(input) => input,
            Err(done) => return done,
        };
        self.run_with_input(id, params, system_clipboard, &dropped)
    }

    /// The Paste whose profile question was just answered, run with `params` (the answers in `profiles`) over the
    /// objects or formatted text it took from the clipboard when it asked: the clipboard is not read again.
    pub(crate) fn resume_paste(&mut self, id: &str, params: Value) -> Result<Value, String> {
        let dropped = match self.asked_paste.take() {
            Some(asked) => {
                self.session.clipboard = asked.clipboard;
                self.session.text_clipboard = asked.text_clipboard;
                asked.dropped
            }
            None => Vec::new(),
        };
        self.run_with_input(id, params, true, &dropped)
    }

    /// [`Self::run`] once the clipboard's content is in `params` and the session's clipboards (`dropped`: what the
    /// pasted copy loses).
    fn run_with_input(&mut self, id: &str, mut params: Value, system_clipboard: bool, dropped: &[String]) -> Result<Value, String> {
        let id = self.svg_paste(id, &mut params);
        // Copied objects paste on the spread in view.
        if matches!(id, "edit.paste" | "edit.pasteInPlace" | "edit.pasteSvg")
            && let Some(spread) = canvas::current_spread(self)
            && let Some(p) = params.as_object_mut()
        {
            p.entry("spread").or_insert(json!(spread));
        }
        Self::ask_paste_profiles(id, &mut params, !self.in_control);
        let r = self.session.execute(id, &params).map_err(|e| e.to_string());
        self.after_engine();
        self.announce_place_command(id, r.is_ok());
        if self.ask_paste_question(id, &params, &r, dropped) {
            return r;
        }
        // Where a save or an open gave the document its file, that path is resolved once here, in
        // the I/O path that just ran (#2712): resolving can block on an unreachable share, and the
        // export-name proposal reads the cache alone rather than paying that on the UI thread. A
        // save also moves the name remembered while the document had none to that file's key, so a
        // pre-save export's name is proposed after the save and nothing is left under the uid for
        // another file to pick up.
        if r.is_ok() && matches!(id, "file.save" | "file.saveAs" | "file.open" | "file.openIdml" | "file.openBytes") {
            self.cache_pdf_export_file_key();
            if matches!(id, "file.save" | "file.saveAs") {
                self.settle_pdf_export_name();
            }
        }
        // The file was written, but the Book could not record its table of contents as current.
        if let Ok(v) = &r
            && let Some(warning) = v.get("bookTocWarning").and_then(Value::as_str)
        {
            let file = self.session.active().map(|st| st.doc.title.clone()).unwrap_or_default();
            if self.quitting.is_none() {
                self.show_warnings("Book Table of Contents", &file, &json!({"warnings": [warning]}));
            } else {
                self.status(format!("{file}: {warning}"));
            }
        }
        if matches!(id, "toc.generate" | "toc.update") && r.as_ref().is_ok_and(|v| v["pendingSave"] == true) {
            let page = self.session.active().and_then(|st| {
                let toc = st.doc.tocs.iter().find(|t| t.scope == designcraft_doc::TocScope::EntireBook)?;
                let frame = st.doc.story(toc.story)?.frames.first()?;
                st.doc.page_of_item(*frame)
            });
            if let Some(page) = page {
                canvas::go_to_page(self, page);
            }
            self.ui.status.clear();
        }
        let status_before = std::mem::take(&mut self.ui.status);
        match &r {
            Err(e) => {
                self.refusal_notice(id, e);
            }
            // What was copied goes to the system clipboard too, whichever way Copy was chosen.
            Ok(v) if system_clipboard && matches!(id, "edit.copy" | "edit.cut") => self.copy_to_system_clipboard(v),
            // Under control it goes to the control clipboard, never the user's.
            Ok(v) if matches!(id, "edit.copy" | "edit.cut") => self.copy_to_control_clipboard(v),
            // Pages brought from another document report, as a paste does, what came without its shortcut.
            Ok(v)
                if matches!(
                    id,
                    "edit.paste"
                        | "edit.pasteInPlace"
                        | "edit.pasteInto"
                        | "edit.pasteSvg"
                        | "layout.pages.moveToDocument"
                        | "layout.pages.copyFromDocument"
                ) =>
            {
                self.paste_notice(dropped, v.get("warnings"))
            }
            Ok(v) if id == "layout.pages.applyParent" => self.unflowed_notice(v),
            Ok(v) if id == "type.toggleGridAlign" => self.grid_align_notice(v),
            Ok(v) => self.text_notice(id, v),
        }
        self.note_dropped_actions(&r, status_before);
        if r.is_ok() && matches!(id, "file.open" | "file.openIdml" | "file.openBytes") {
            if self.ui.dialog.as_ref().is_some_and(|d| d.id == "findFont") {
                self.ui.dialog = None;
            }
            match self.session.execute("font.list", &json!({})) {
                Ok(fonts)
                    if fonts.as_array().is_some_and(|fonts| {
                        fonts.iter().any(|f| f["inStylesOnly"] != true && (f["missing"] == true || f["styleMissing"] == true))
                    }) =>
                {
                    self.ui.dialog = Some(dialogs::Dialog::new("findFont", json!({"_fonts": fonts, "onOpen": true})));
                }
                Err(e) => self.status(e.to_string()),
                _ => {}
            }
        }
        if r.is_ok()
            && matches!(
                id,
                "font.replace"
                    | "font.reload"
                    | "edit.undo"
                    | "edit.redo"
                    | "edit.history.go"
                    | "edit.history.delete"
                    | "edit.history.clear"
                    | "edit.history.newDocument"
            )
            && let Some(dialog) = self.ui.dialog.as_mut().filter(|d| d.id == "findFont")
        {
            dialog.fields.remove("_fonts");
        }
        r
    }

    /// Handle requests produced by tools/commands (dialogs, view changes, file pickers), and keep
    /// the agent roots of a document a command just opened ([`Self::note_link_open_roots`]).
    pub fn after_engine(&mut self) {
        self.note_link_open_roots();
        let reqs = std::mem::take(&mut self.session.ui_requests);
        for r in reqs {
            let was_find = self.ui.dialog.as_ref().is_some_and(|d| d.id == "findChange");
            match r {
                UiRequest::Dialog { id, params } if id == "colorTheme" => dialogs::open_color_theme(self, params),
                UiRequest::Dialog { id, params } if id == "frameSize" => {
                    let d = dialogs::frame_size_dialog(self, params);
                    dialogs::replace_dialog(self, d);
                }
                UiRequest::Dialog { id, params } => dialogs::replace_dialog(self, dialogs::Dialog::new(&id, params)),
                UiRequest::View { params } => canvas::apply_view_request(self, &params),
                UiRequest::Status { text, .. } if text.is_empty() => self.ui.status.clear(),
                UiRequest::Status { text, params } => self.say(&text, &params),
                UiRequest::TextPlaced { frames, pages, left, from_first_frame } => {
                    let said = canvas::text_placed_message(&self.ui.language, frames, pages, left, from_first_frame);
                    self.status_announced(said);
                }
                UiRequest::PagesReflowed { added, removed } => {
                    let said = pages_reflowed_message(&self.ui.language, added, removed);
                    self.status_announced(said);
                }
                UiRequest::Pick { purpose, params } => {
                    let _ = params;
                    let _ = self.pick_and_open(&purpose);
                }
            }
            // Release only when the request actually replaces Find, including a native PDF picker.
            if was_find && self.ui.dialog.as_ref().is_none_or(|d| d.id != "findChange") {
                self.session.reset_find_scope();
            }
        }
        canvas::apply_view_shifts(self);
        // New documents get a fitted view.
        if let Some(st) = self.session.active() {
            let uid = st.uid;
            self.views.entry(uid).or_default();
        }
        crate::panels::pages::reconcile_selection(self);
    }

    pub fn select_tool(&mut self, id: &str) {
        let _ = self.run("tool.select", json!({"tool": id}));
        self.ui.flyout = None;
    }

    /// Vector art copied in another app (Illustrator, VectorCraft, Figma) is SVG markup on the
    /// system clipboard: with no insertion point it pastes as editable paths where text would go.
    fn svg_paste<'a>(&self, id: &'a str, params: &mut Value) -> &'a str {
        let typing = self.session.active().is_some_and(|d| d.selection.text.is_some());
        match params.as_object_mut() {
            Some(o) if id == "edit.paste" && !typing && o.get("text").and_then(Value::as_str).is_some_and(designcraft_engine::cmd::is_svg_markup) => {
                if let Some(svg) = o.remove("text") {
                    o.insert("svg".into(), svg);
                }
                "edit.pasteSvg"
            }
            _ => id,
        }
    }

    /// The status text of refused command `id`, which some also say in the live region.
    fn refusal_notice(&mut self, id: &str, e: &str) {
        let story_step = id.starts_with("select.") && id.ends_with("FrameInStory");
        let path_type = matches!(id, "type.onPath" | "type.pathOptions");
        // A refused break, refused type on a path and the refusal at the end of a story (without the command's
        // id) are said in the user's language.
        let said = match e.strip_prefix(id).and_then(|e| e.strip_prefix(": ")).filter(|_| story_step) {
            Some(why) => crate::i18n::tr(&self.ui.language, why),
            None if path_type || id == "text.insertBreak" => crate::i18n::tr(&self.ui.language, e),
            None => e,
        };
        self.status(said.to_owned());
        // A refused paste happens away from the keyboard focus: say it aloud too. A refused break leaves
        // the text and the caret as they were, and at the end of a story and on a path without type the
        // selection stays, so nothing else tells of those.
        if story_step || path_type || matches!(id, "edit.paste" | "edit.pasteInPlace" | "edit.pasteInto" | "edit.pasteSvg" | "text.insertBreak") {
            self.ui.status_announce = Some(self.ui.status.clone());
        }
    }

    /// Shows and says the English message `text` in the user's language, its `{name}` placeholders filled
    /// from `values`.
    fn say(&mut self, text: &str, values: &Value) {
        let mut said = crate::i18n::tr(&self.ui.language, text).to_owned();
        for (name, value) in values.as_object().into_iter().flatten() {
            let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            said = said.replace(&format!("{{{name}}}"), &value);
        }
        self.status_announced(said);
    }

    /// Apply Parent names, in the status bar and the live region, the pages whose primary text frame
    /// stayed because the parent has none.
    fn unflowed_notice(&mut self, result: &Value) {
        let Some(st) = self.session.active() else { return };
        let count = st.doc.page_count();
        let pages: Vec<usize> =
            result["unflowed"].as_array().into_iter().flatten().filter_map(|p| usize::try_from(p.as_u64()?).ok()).filter(|p| *p < count).collect();
        if pages.is_empty() {
            return;
        }
        let pages = designcraft_doc::page_range::format_page_range(&st.doc, &pages, designcraft_doc::page_range::PageNumbering::Absolute);
        let text = crate::i18n::tr(&self.ui.language, "Primary frame missing on the new parent: pages {pages}.").replace("{pages}", &pages);
        self.status_announced(text);
    }

    /// Says what a text command did beyond the change on the page.
    fn text_notice(&mut self, id: &str, result: &Value) {
        match id {
            "text.insertBreak" if result.get("notApplied").is_some() => {
                let said = if result["notApplied"][0]["reason"] == designcraft_engine::cmd::text::FOOTNOTE_NOT_SPLIT {
                    "Footnotes don't split yet, so the break doesn't move the text after it to the next column."
                } else {
                    // The document keeps its earlier composition rules, which don't end a line there.
                    "This document uses earlier composition rules; the break takes effect after Document Setup › Use current composition rules."
                };
                self.status_announced(crate::i18n::tr(&self.ui.language, said).to_owned());
            }
            "type.onPath" => self.path_type_notice(),
            "type.pathOptions" if result["deleted"] == true => self.path_type_deleted_notice(result),
            _ => self.row_start_notice(id, result),
        }
    }

    /// Says which stretch of the path the type that was just put on it has.
    fn path_type_notice(&mut self) {
        let Some(st) = self.session.active() else { return };
        let frame = st.selection.text.and_then(|t| t.frame).and_then(|id| st.doc.item(id));
        let Some((_, covered)) = frame.and_then(|it| st.doc.path_type_stretch(it)) else { return };
        let (text, values) = designcraft_tools::path_marks::placed_message(&st.doc, &covered);
        self.say(&text, &values);
    }

    /// Says how many objects Delete Type from Path took the type off, and how to show a path that has
    /// neither a fill nor a stroke.
    fn path_type_deleted_notice(&mut self, result: &Value) {
        let lang = &self.ui.language;
        let count = result["objects"].as_array().map_or(0, Vec::len).to_string();
        let deleted = crate::i18n::tr(lang, "Delete Type from Path: objects changed: {count}.").replace("{count}", &count);
        let said = if result["invisible"].as_u64().is_some_and(|n| n > 0) {
            let hidden = crate::i18n::tr(lang, "The path has no fill or stroke. Press {key} to show it.");
            let key = crate::menus::shortcut_of(self, "color.defaultFillStroke").unwrap_or_else(|| "D".into());
            format!("{deleted} {}", hidden.replace("{key}", &key))
        } else {
            deleted
        };
        self.status_announced(said);
    }

    /// Says that Type › Align to Grid turned the alignment on or off, and where it doesn't reach the text: the change is
    /// away from the focus, which stays in the text.
    fn grid_align_notice(&mut self, result: &Value) {
        let on = result["aligned"] == true;
        let said = crate::i18n::tr(&self.ui.language, if on { "Align to Baseline Grid on" } else { "Align to Baseline Grid off" });
        let said = match crate::panels::properties::grid_note(self) {
            Some(note) => format!("{said}. {note}"),
            None => said.to_owned(),
        };
        self.status_announced(said);
    }

    fn announce_place_command(&self, id: &str, ok: bool) {
        if ok && matches!(id, "place.cycle" | "place.skip" | "place.cancel") {
            canvas::announce_loaded_cursor(self);
        }
    }

    /// A Start Row change from a shortcut happens away from focus: say it in the status bar.
    fn row_start_notice(&mut self, id: &str, result: &Value) {
        if let Some(msg) = row_start_message(id, result) {
            self.status(crate::i18n::tr(&self.ui.language, msg));
        }
    }
}

/// What a Start Row change says in the status bar: only a change, which the result names in
/// `start` (a typed break character's result also has `startRow`).
fn row_start_message(id: &str, result: &Value) -> Option<&'static str> {
    let start = match id {
        "table.setKeepOptions" => result.get("start")?,
        "text.insert" | "text.insertBreak" => result.get("startRow").and(result.get("start"))?,
        _ => return None,
    };
    Some(match start.as_str()? {
        "anywhere" => "Row starts anywhere",
        "nextColumn" => "Row starts in next column",
        "nextFrame" => "Row starts in next frame",
        "nextPage" => "Row starts on next page",
        "nextOddPage" => "Row starts on next odd page",
        "nextEvenPage" => "Row starts on next even page",
        _ => return None,
    })
}

/// What Smart Text Reflow did to the pages, for the status line and the live region.
fn pages_reflowed_message(lang: &str, added: usize, removed: usize) -> String {
    let counted = |n: usize, one: &'static str, many: &'static str| match n {
        0 => None,
        1 => Some(crate::i18n::tr(lang, one).to_owned()),
        n => Some(crate::i18n::tr(lang, many).replace("{n}", &n.to_string())),
    };
    let added = counted(added, "Smart Text Reflow added 1 page.", "Smart Text Reflow added {n} pages.");
    let removed = counted(removed, "Smart Text Reflow removed 1 empty page.", "Smart Text Reflow removed {n} empty pages.");
    [added, removed].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A break character that set no new Start Row (the row had it already) is not announced.
    #[test]
    fn only_a_start_row_change_is_announced() {
        let unchanged = json!({"rows": [1, 1], "changed": 0, "skipped": 0, "merged": 0, "startRow": "nextFrame"});
        assert_eq!(row_start_message("text.insert", &unchanged), None);
        assert_eq!(row_start_message("table.setKeepOptions", &unchanged), None);
        let set = json!({"rows": [1, 1], "changed": 1, "skipped": 0, "merged": 0, "start": "nextFrame", "startRow": "nextFrame"});
        assert!(row_start_message("text.insert", &set).is_some());
        assert!(row_start_message("table.setKeepOptions", &set).is_some());
        assert_eq!(row_start_message("text.insert", &json!({"start": "nextFrame"})), None, "typing that set no Start Row");
    }
}
