//! The look every dialog's form has: one label column for a page, groups under a bold heading with a thin line between
//! them, and one width for each kind of value. [`form_look`] sets it for what a dialog shows, through the framework's
//! own values and tokens; the parts here ([`FormPage`], [`group`], [`fields`], [`FieldWidth`]) are what the forms are
//! made of, so no form spells out a look of its own.

use craft_behavior::{Metrics, Proposal, Sense};
use craft_ui_panels::sections::{HeaderStrength, Section};
use craft_ui_widgets::contract::{
    BodyCx, CaptionAlign, CaptionColon, CaptionInk, Common, Component, Container, ContainerProps, Cx, FormLabelColumn, Gap, HeaderRegion, LabelKind,
    Props as _, QuietHeader, Role, SectionRhythm, Show as _, ShowContainer as _, SideLabel, Sizing, UncaptionedRows, WrapWidth,
};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::runtime::env::{Env, with_env, with_values};
use craft_ui_widgets::style::{ComponentStyle, StyleCx, TokenAdjust};
use craft_ui_widgets::text::TextField;
use egui::{Rect, Ui};

/// The distances and the field widths of a dialog's form, each from the theme's own sizes, so a theme or a density that
/// changes those changes a dialog with them: rows stand a gap between neighbouring controls apart (8 points in the
/// compact sizes), as a label and its field do, groups a roomy pad (16), and a number is as wide as a short text (84).
static FORM_SIZES: TokenAdjust = TokenAdjust::new("designcraft.dialog_form", |tokens, _| {
    tokens.space.gap.row = tokens.space.gap.item;
    tokens.space.gap.section = tokens.space.pad.roomy;
    tokens.space.gap.inline = tokens.space.gap.item;
    let length = &mut tokens.size.length;
    length.short = (length.short * 0.875).round();
    length.number.md = length.short;
});

/// Whether the content is a dialog's form: a part that panels and dialogs share joins the page's label column only there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, craft_ui_widgets::contract::MemoProps)]
struct InForm(bool);

impl craft_ui_widgets::runtime::env::EnvValue for InForm {
    fn root() -> Self {
        InForm(false)
    }
}

/// Runs `body` with the look of a dialog's form.
pub(crate) fn form_look<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    with_env(
        ui,
        |scope| {
            scope.adjust_tokens(&FORM_SIZES);
            scope.values.set(InForm(true));
            scope.values.set(CaptionAlign::Start);
            scope.values.set(CaptionInk::Normal);
            // The framework adds no colon of its own; `bare` takes off the one a caption shared with the panels ends in.
            scope.values.set(CaptionColon::Bare);
            scope.values.set(SectionRhythm::Spaced);
            // A page's first group stands at its top, with no line above it.
            scope.values.set(QuietHeader::Heads);
            // A check box among labelled fields lines up with the fields; `group` and `fields` say so for what they hold.
            scope.values.set(UncaptionedRows::Start);
        },
        body,
    )
}

/// Runs `body` as what stands under a page's title: its first group has a line above it, as the others have.
pub(crate) fn under_title<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    with_values(
        ui,
        |values| {
            values.set(QuietHeader::Ruled);
        },
        body,
    )
}

/// Whether `ui` shows a dialog's form.
pub(crate) fn in_form(ui: &Ui) -> bool {
    Env::of(ui).view().get::<InForm>().0
}

/// `caption` without the colon it ends in, in any language's writing (French puts a space before it).
pub(crate) fn bare(caption: &str) -> &str {
    let text = caption.trim_end();
    text.strip_suffix([':', '\u{ff1a}']).map_or(caption, str::trim_end)
}

/// A field labelled `label`. A dialog's form shows the label without the colon it ends in, and a panel shows it whole;
/// assistive technology reads the same name in both.
pub(crate) fn labelled<'a>(ui: &Ui, label: impl Into<String>) -> Field<'a> {
    let label = label.into();
    let shown = bare(&label);
    if !in_form(ui) || shown.len() == label.len() {
        return Field::new(label);
    }
    let side = SideLabel::new().kind(LabelKind::Short(shown.to_owned().into()));
    Field::new(label).side(side)
}

/// The style of a page: no look of its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FormPageStyle;

impl ComponentStyle for FormPageStyle {
    fn metrics(&self) -> Metrics {
        Metrics::new()
    }
}

/// A page of a dialog, or a whole dialog without pages: its groups one under another. The labels of all its [`fields`]
/// share one column as wide as the widest, so every field starts on one line. The column takes at most half the page: a
/// longer label wraps onto more lines there, whole, and the fields keep their room.
#[derive(craft_ui_widgets::contract::Component, craft_ui_widgets::contract::Props)]
#[component(container, unregistered)]
pub(crate) struct FormPage {
    #[common]
    common: Common,
    #[container]
    props: ContainerProps,
}

impl FormPage {
    pub(crate) fn new() -> Self {
        FormPage {
            common: Common::new(),
            props: ContainerProps::new().sizing(Sizing::FillWidth).label_column(true).header(HeaderRegion::new().heads(true)),
        }
    }

    /// Column `at` of groups side by side in a row, its groups one under another, as wide as they need. The first takes the
    /// page's label column, a later one a label column of its own.
    pub(crate) fn in_row(at: usize) -> Self {
        let mut page = Self::new();
        page.props = page.props.label_column(at > 0).sizing(Sizing::Content);
        page
    }

    /// A group of a page without a heading: the thin line above it, and its rows in the page's label column.
    pub(crate) fn untitled_group() -> Self {
        let line = HeaderRegion::new().rule_above(true).gap(Gap::Stack);
        FormPage { common: Common::new(), props: ContainerProps::new().sizing(Sizing::FillWidth).header(line) }
    }
}

impl Component for FormPage {
    const ROLE: Role = Role::None;
    type Style = FormPageStyle;
    type Output = egui::Response;

    fn style(_: &StyleCx<'_>, _: FormPageStyleKey) -> FormPageStyle {
        FormPageStyle
    }

    fn sense(&self) -> Sense {
        Sense::empty()
    }

    fn finish(self, cx: Cx<'_, Self>) -> egui::Response {
        cx.response.clone()
    }
}

impl Container for FormPage {}

/// A group of a dialog's form titled `title`: a bold heading over its rows, with a thin line between it and what stands
/// above it on the page. A check box that turns the whole group on is its gate (`Section::gate`), in the heading row.
pub(crate) fn group<'a>(title: impl Into<String>) -> Section<'a> {
    Section::fixed(bare(&title.into()).to_owned())
}

/// A [`group`] whose title holds a name the user gave: the title stands as it is, with a colon the name ends in.
pub(crate) fn named_group<'a>(title: impl Into<String>) -> Section<'a> {
    Section::fixed(title.into())
}

/// A group inside a [`group`]: a plain heading with no line.
pub(crate) fn subgroup<'a>(title: impl Into<String>) -> Section<'a> {
    Section::fixed(bare(&title.into()).to_owned()).strength(HeaderStrength::Subheading)
}

/// Labelled fields named `label` for assistive technology. They share the page's label column, and the check boxes among
/// them line up with the fields. Fields beside others in a row take [`Fields::in_row`].
pub(crate) fn fields(label: impl Into<String>) -> Fields {
    Fields(FieldGroup::new(label.into()).joined(true), 0.0)
}

/// See [`fields`].
pub(crate) struct Fields(FieldGroup, f32);

impl Fields {
    pub(crate) fn id_salt(self, salt: impl egui::AsIdSalt) -> Self {
        Fields(self.0.id_salt(salt), self.1)
    }

    pub(crate) fn enabled(self, on: bool) -> Self {
        Fields(self.0.enabled(on), self.1)
    }

    /// The fields have a label column of their own: a dialog of one group, with no [`FormPage`] around.
    pub(crate) fn own_column(self) -> Self {
        Fields(self.0.joined(false), self.1)
    }

    /// The fields are column `at` of a row of fields, as wide as they need. The first takes the page's label column, a
    /// later one a label column of its own.
    pub(crate) fn in_row(self, at: usize) -> Self {
        Fields(self.0.joined(at == 0).sizing(Sizing::Content), self.1)
    }

    /// The fields are column `at` of [`columns`]: a column of a row where they stand `beside` each other, and rows in the
    /// page's label column where they stand one below the other.
    pub(crate) fn column(self, beside: bool, at: usize) -> Self {
        if beside { self.in_row(at) } else { self }
    }

    /// [`in_row`](Self::in_row)`(1)` for fields that start on one line with others which don't share their label column:
    /// the column is at least as wide as the widest of `labels`, the labels of all of them.
    pub(crate) fn second_column(mut self, ui: &Ui, labels: &[String]) -> Self {
        self.1 = labels.iter().map(|label| Text::new(label.clone()).measure_in(ui, Proposal::Ideal).x).fold(0.0_f32, f32::max);
        self.in_row(1)
    }

    /// [`column`](Self::column)`(beside, 1)` whose labels, beside the first column, are aligned as in
    /// [`second_column`](Self::second_column).
    pub(crate) fn second_of(self, beside: bool, ui: &Ui, labels: &[String]) -> Self {
        if beside { self.second_column(ui, labels) } else { self }
    }

    /// Draws the fields and returns where they are.
    pub(crate) fn show(self, ui: &mut Ui, mut body: impl FnMut(&mut Ui, &mut BodyCx<'_>)) -> Rect {
        let Fields(group, least) = self;
        let show = |ui: &mut Ui| group.show(ui, |ui, cx| with_fields(ui, |ui| body(ui, cx))).output.rect;
        if least > 0.0 {
            with_values(
                ui,
                |values| {
                    values.set(FormLabelColumn::at_least(least));
                },
                show,
            )
        } else {
            show(ui)
        }
    }
}

/// Columns of [`fields`] side by side, or one below the other where the page is too narrow for them. `body` draws them,
/// each with [`Fields::column`], and is told whether they stand side by side. It runs once more than it shows, to measure
/// the columns beside each other. What it draws has the same ids in both forms, so a field keeps the keyboard, the cursor
/// and a text not entered yet when the page gets wider or narrower.
pub(crate) fn columns(ui: &mut Ui, id_salt: impl egui::AsIdSalt, mut body: impl FnMut(&mut Ui, bool)) {
    let id = ui.make_persistent_id(("dialog_columns", id_salt));
    let row = |salt: &'static str| Row::new().id_salt((id, salt)).gap(Gap::Section);
    if own_width(ui, row, |ui| body(ui, true)) <= ui.available_width() + 0.5 {
        row(PLACE).show(ui, |ui, _| body(ui, true));
    } else {
        // The framework draws the children of a row in a child `Ui` of the container's body, and those of a stack in the body
        // itself. An id counts every `Ui` above it, so here the children get that child `Ui` too.
        below(ui, id, |ui| {
            ui.scope(|ui| body(ui, false));
        });
    }
}

/// Two controls that share a row in halves, or stand one below the other where the page is too narrow for them, as
/// [`columns`]. `body` draws the first for 0 and the second for 1.
pub(crate) fn pair(ui: &mut Ui, id_salt: impl egui::AsIdSalt, mut body: impl FnMut(&mut Ui, usize)) {
    let id = ui.make_persistent_id(("dialog_pair", id_salt));
    let row = |salt: &'static str| Row::new().id_salt((id, salt));
    // In the page each of them fills its half; as wide as they need, they tell what the halves must hold.
    let wide = own_width(ui, row, |ui| {
        for at in 0..2 {
            fields("").id_salt(at).in_row(at).show(ui, |ui, _| body(ui, at));
        }
    });
    // Children that fill a row are drawn deeper in it than others, so each half has an id of its own in both forms.
    let halves = |ui: &mut Ui| {
        for at in 0..2 {
            Stack::new().id(id.with(("half", at))).fill_width().show(ui, |ui, _| body(ui, at));
        }
    };
    if wide <= ui.available_width() + 0.5 {
        let mut halves = halves;
        row(PLACE).show(ui, |ui, _| halves(ui));
    } else {
        below(ui, id, halves);
    }
}

/// The salt of the container that [`columns`] and [`pair`] draw in, the same in both of their forms.
const PLACE: &str = "place";

#[cfg(test)]
thread_local! {
    /// How often [`columns`] and [`pair`] drew their second part below the first.
    pub(crate) static STACKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Draws what stands beside each other one below the other.
fn below(ui: &mut Ui, id: egui::Id, mut body: impl FnMut(&mut Ui)) {
    #[cfg(test)]
    STACKED.set(STACKED.get() + 1);
    Stack::new().id_salt((id, PLACE)).fill_width().show(ui, |ui, _| body(ui));
}

/// How wide `row` with `body` is where nothing limits it.
fn own_width(ui: &Ui, row: impl Fn(&'static str) -> Row, mut body: impl FnMut(&mut Ui)) -> f32 {
    // More room than any row of controls needs, and finite: a child that fills can't divide an endless one.
    const AMPLE: f32 = 10_000.0;
    // The page's label column can have another width in a measuring run of the page than where the page is drawn. Under one
    // id the two answers would count as a change of the row in every frame, and repeat the frame.
    let salt = if craft_ui_widgets::runtime::measure::active(ui.ctx()) { "measured width" } else { "width" };
    row(salt).measure_with_env(ui.ctx(), &Env::of(ui), Proposal::Width(AMPLE), |ui, _| body(ui)).x
}

/// Controls one after another on a line, which goes on below where the page is too narrow for all of them: a label with its
/// menu and a button, a check box with its field. What belongs to the label column of the page, or in halves, takes
/// [`columns`] or [`pair`].
pub(crate) fn line_of(id_salt: impl egui::AsIdSalt) -> Row {
    Row::new().id_salt(id_salt).wrap(true).wrap_width(WrapWidth::Room)
}

/// Runs `body` with its check boxes lined up with the fields of the page.
pub(crate) fn with_fields<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    with_values(
        ui,
        |values| {
            values.set(UncaptionedRows::ControlColumn);
        },
        body,
    )
}

/// How wide a field is, by the kind of value it holds. A menu needs none: it is as wide as its longest entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldWidth {
    /// A number or a measure, and a text of a few characters (a prefix, a page range's end).
    Short,
    /// A name or a few words.
    Text,
    /// A path, a list, a pattern: the width of the page.
    Long,
}

/// The characters a [`FieldWidth::Short`] field holds; the theme's short length is its least width.
const SHORT_CHARS: u16 = 8;

/// A text field as wide as its kind of value needs.
pub(crate) trait FitsValue {
    fn fits(self, width: FieldWidth) -> Self;
}

impl<C: craft_behavior::Codec + Clone + 'static> FitsValue for TextField<'_, C> {
    fn fits(self, width: FieldWidth) -> Self {
        match width {
            FieldWidth::Short => self.width_chars(SHORT_CHARS),
            FieldWidth::Text => self,
            FieldWidth::Long => self.sizing(Sizing::FillWidth),
        }
    }
}
