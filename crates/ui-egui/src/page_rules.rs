//! Liquid page rules in the window: the list every picker and menu shows, how a page's rule is named, the pages a menu
//! choice goes to, and what is said about it.

use craft_ui_widgets::contract::Entry;
use designcraft_doc::page_range::{PageNumbering, format_page_range};
use designcraft_doc::{Document, LiquidRule, ParentInfo, SpreadId, SpreadRef};
use designcraft_tools::liquid_rule_label as label;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::i18n::tr;

/// The page rules in the order pickers and menus list them.
pub(crate) const LIQUID_RULES: [LiquidRule; 6] =
    [LiquidRule::Off, LiquidRule::Scale, LiquidRule::ReCenter, LiquidRule::GuideBased, LiquidRule::ObjectBased, LiquidRule::ControlledByParent];

/// The rule stored on page `pi` of spread `sr`, and for Based on Parent the one it comes down to.
pub(crate) fn shown(lang: &str, d: &Document, sr: SpreadRef, pi: usize) -> String {
    let Some(page) = d.spread(sr).and_then(|sp| sp.pages.get(pi)) else { return String::new() };
    if page.liquid != LiquidRule::ControlledByParent {
        return tr(lang, label(page.liquid)).to_owned();
    }
    if matches!(sr, SpreadRef::Doc(_)) && d.parent_page(page).is_none() {
        return tr(lang, "Based on Parent (no parent page)").to_owned();
    }
    let effective = tr(lang, label(d.effective_page_rule(sr, pi)));
    tr(lang, "Based on Parent ({rule})").replace("{rule}", effective)
}

/// The entries of a picker for the rule of page `pi` of spread `sr`, valued by their index in [`LIQUID_RULES`]. The page's own
/// rule is named as [`shown`] says it. That is the entry's label, not its closed label: a screen reader reads the label.
pub(crate) fn entries(lang: &str, d: &Document, sr: SpreadRef, pi: usize) -> Vec<Entry<usize>> {
    let own = d.spread(sr).and_then(|sp| sp.pages.get(pi)).map(|page| page.liquid);
    let entry = |(i, rule): (usize, &LiquidRule)| {
        Entry::new(i, if own == Some(*rule) { shown(lang, d, sr, pi) } else { tr(lang, label(*rule)).to_owned() })
    };
    LIQUID_RULES.iter().enumerate().map(entry).collect()
}

/// Every name an entry of [`entries`] can have, whatever the page.
pub(crate) fn every_entry(lang: &str) -> Vec<Entry<usize>> {
    let rules = LIQUID_RULES.iter().filter(|rule| **rule != LiquidRule::ControlledByParent);
    let based = rules.map(|rule| tr(lang, "Based on Parent ({rule})").replace("{rule}", tr(lang, label(*rule))));
    let plain = LIQUID_RULES.iter().map(|rule| tr(lang, label(*rule)).to_owned());
    let names = plain.chain(based).chain(std::iter::once(tr(lang, "Based on Parent (no parent page)").to_owned()));
    names.enumerate().map(|(i, name)| Entry::new(i, name)).collect()
}

/// The index of `rule` in [`LIQUID_RULES`].
pub(crate) fn index_of(rule: LiquidRule) -> Option<usize> {
    LIQUID_RULES.iter().position(|r| *r == rule)
}

/// Pages that take a rule together.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RulePages {
    /// 0-based document pages, in order.
    Pages(Vec<usize>),
    /// Every page of these parents.
    Parents(Vec<SpreadId>),
    ParentPage(SpreadId, usize),
}

impl RulePages {
    /// Page `pi` of spread `sr`.
    pub(crate) fn one(d: &Document, sr: SpreadRef, pi: usize) -> Option<RulePages> {
        Some(match sr {
            SpreadRef::Doc(si) => RulePages::Pages(vec![d.first_page_of_spread(si).saturating_add(pi)]),
            SpreadRef::Parent(si) => RulePages::ParentPage(d.parents.get(si)?.id, pi),
        })
    }

    fn params(&self, rule: LiquidRule) -> Value {
        match self {
            RulePages::Pages(pages) => json!({"rule": rule, "pages": pages.iter().map(|p| p.saturating_add(1)).collect::<Vec<_>>()}),
            RulePages::Parents(ids) => json!({"rule": rule, "parents": ids.iter().map(|id| id.0).collect::<Vec<_>>()}),
            RulePages::ParentPage(id, page) => json!({"rule": rule, "parent": id.0, "page": page}),
        }
    }

    fn places(&self, d: &Document) -> Vec<(SpreadRef, usize)> {
        match self {
            RulePages::Pages(pages) => pages.iter().filter_map(|p| d.page_loc(*p)).map(|(si, pi)| (SpreadRef::Doc(si), pi)).collect(),
            RulePages::Parents(ids) => {
                let parents = ids.iter().filter_map(|id| d.parent_index(*id)).filter_map(|si| Some((si, d.parents.get(si)?)));
                parents.flat_map(|(si, sp)| (0..sp.pages.len()).map(move |pi| (SpreadRef::Parent(si), pi))).collect()
            }
            RulePages::ParentPage(id, page) => d.parent_index(*id).map(|si| (SpreadRef::Parent(si), *page)).into_iter().collect(),
        }
    }

    /// "page 3", "pages 3 to 5", "parent A-Parent", in the interface language.
    fn named(&self, app: &DesignApp, d: &Document) -> String {
        let lang = &app.ui.language;
        let parent = |id: &SpreadId| {
            let info = d.parent_index(*id).and_then(|si| d.parents.get(si)).and_then(|sp| sp.parent.as_ref());
            info.map(ParentInfo::label).unwrap_or_default()
        };
        let page = |abs: &usize| app.session.page_label(*abs);
        match self {
            RulePages::Pages(pages) => match pages.as_slice() {
                [one] => tr(lang, "page {page}").replace("{page}", &page(one)),
                [first, .., last] if last.saturating_sub(*first) == pages.len().saturating_sub(1) => {
                    tr(lang, "pages {first} to {last}").replace("{first}", &page(first)).replace("{last}", &page(last))
                }
                _ => {
                    let numbering = if app.session.prefs.absolute_page_numbers { PageNumbering::Absolute } else { PageNumbering::Section };
                    tr(lang, "pages {pages}").replace("{pages}", &format_page_range(d, pages, numbering))
                }
            },
            RulePages::Parents(ids) if ids.len() != 1 => {
                tr(lang, "parents {parents}").replace("{parents}", &ids.iter().map(parent).collect::<Vec<_>>().join(", "))
            }
            RulePages::Parents(ids) => tr(lang, "parent {parent}").replace("{parent}", &ids.iter().map(parent).collect::<String>()),
            RulePages::ParentPage(id, _) => tr(lang, "parent {parent}").replace("{parent}", &parent(id)),
        }
    }
}

/// The pages a choice in Layout › Liquid Layout goes to: the page selected with the Page tool, else the pages or parents
/// the Pages panel shows as selected, else the page in view.
pub(crate) fn target(app: &DesignApp) -> Option<RulePages> {
    let st = app.session.active()?;
    if app.session.tool_id() == "page"
        && let Some((sr, pi)) = st.canvas_layout().selected_page(&st.doc, &st.selection)
    {
        return RulePages::one(&st.doc, sr, pi);
    }
    let (pages, parents) = crate::panels::pages::selected(app);
    if !pages.is_empty() {
        return Some(RulePages::Pages(pages));
    }
    if !parents.is_empty() {
        return Some(RulePages::Parents(parents));
    }
    let (sr, pi) = crate::canvas::page_target(app)?;
    RulePages::one(&st.doc, sr, pi)
}

/// Gives `pages` the rule and says so.
pub(crate) fn set(app: &mut DesignApp, rule: LiquidRule, pages: &RulePages) -> Result<Value, String> {
    let done = app.run("liquid.pageRule", pages.params(rule))?;
    if let Some(d) = app.session.active().map(|st| st.doc.clone()) {
        let lang = &app.ui.language;
        let said = tr(lang, "Liquid Page Rule: {rule}, {pages}.").replace("{rule}", tr(lang, label(rule))).replace("{pages}", &pages.named(app, &d));
        app.status_announced(said);
    }
    Ok(done)
}

/// `app.liquidRule {rule}`: the menu's rows.
pub(crate) fn run_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    if app.session.active().is_none() {
        return Err("no document open".into());
    }
    let Some(rule) = rule_of(p) else {
        return Err("app.liquidRule takes rule: off, scale, reCenter, guideBased, objectBased or controlledByParent".into());
    };
    let pages = target(app).ok_or("no page in view")?;
    set(app, rule, &pages)
}

fn rule_of(p: &Value) -> Option<LiquidRule> {
    serde_json::from_value(p.get("rule")?.clone()).ok()
}

/// Whether the row for the rule in `p` is checked: every page it would go to has that rule.
pub(crate) fn checked(app: &DesignApp, p: &Value) -> bool {
    let (Some(st), Some(rule), Some(pages)) = (app.session.active(), rule_of(p), target(app)) else { return false };
    let places = pages.places(&st.doc);
    let stored = |&(sr, pi): &(SpreadRef, usize)| st.doc.spread(sr).and_then(|sp| sp.pages.get(pi)).map(|pg| pg.liquid);
    !places.is_empty() && places.iter().all(|at| stored(at) == Some(rule))
}

/// What Based on Parent comes down to on the pages the row for the rule in `p` goes to, when that is the same on all.
pub(crate) fn described(app: &DesignApp, p: &Value) -> Option<String> {
    if rule_of(p) != Some(LiquidRule::ControlledByParent) {
        return None;
    }
    let (st, pages) = (app.session.active()?, target(app)?);
    // What each page would follow, whatever rule it has now.
    let mut followed = pages.places(&st.doc).into_iter().map(|(sr, pi)| match sr {
        SpreadRef::Doc(_) => {
            let page = st.doc.spread(sr).and_then(|sp| sp.pages.get(pi)).and_then(|pg| st.doc.parent_page(pg));
            page.map(|parent| if parent.liquid == LiquidRule::ControlledByParent { LiquidRule::Off } else { parent.liquid })
        }
        SpreadRef::Parent(_) => Some(LiquidRule::Off),
    });
    let first = followed.next()?;
    if !followed.all(|rule| rule == first) {
        return None;
    }
    let lang = &app.ui.language;
    Some(match first {
        Some(rule) => tr(lang, "Based on Parent ({rule})").replace("{rule}", tr(lang, label(rule))),
        None => tr(lang, "Based on Parent (no parent page)").to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use LiquidRule::{ControlledByParent, Off, ReCenter, Scale};

    fn app(pages: usize) -> DesignApp {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.ui.language = "en".into();
        app.run("file.new", json!({"pages": pages, "facingPages": false})).unwrap();
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(500.0, 700.0)));
        app
    }

    /// Selects these 0-based pages in the Pages panel.
    fn pick(app: &mut DesignApp, pages: &[usize]) {
        let st = app.session.active().unwrap();
        let ids: Vec<_> = pages.iter().map(|p| st.doc.page(*p).unwrap().id).collect();
        app.ui.pages_selection = Some(crate::state::PagesSelection {
            uid: st.uid,
            identity_epoch: st.identity_epoch,
            removal_seq: st.page_removal_seq,
            checked_revision: st.revision,
            anchor: ids.first().copied(),
            pages: ids,
        });
    }

    fn rules(app: &DesignApp) -> Vec<LiquidRule> {
        app.session.active().unwrap().doc.pages().map(|(_, _, pg)| pg.liquid).collect()
    }

    fn checked_rules(app: &DesignApp) -> Vec<LiquidRule> {
        LIQUID_RULES.into_iter().filter(|rule| checked(app, &json!({"rule": rule}))).collect()
    }

    fn parent(app: &DesignApp) -> SpreadId {
        app.session.active().unwrap().doc.parents[0].id
    }

    #[test]
    fn a_menu_choice_goes_to_the_pages_that_show_as_selected() {
        let mut app = app(5);
        pick(&mut app, &[2, 3]);
        app.run("app.liquidRule", json!({"rule": "reCenter"})).unwrap();
        assert_eq!(rules(&app), [Off, Off, ReCenter, ReCenter, Off]);
        assert_eq!(app.ui.status, "Liquid Page Rule: Re-center, pages 3 to 4.");
        assert_eq!(app.ui.status_announce.as_ref(), Some(&app.ui.status));
        assert_eq!(checked_rules(&app), [ReCenter]);
        pick(&mut app, &[4]);
        assert_eq!(checked_rules(&app), [Off]);
        pick(&mut app, &[1, 2]);
        assert!(checked_rules(&app).is_empty(), "pages with different rules");
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(rules(&app), [Off; 5]);
    }

    #[test]
    fn the_page_tools_page_comes_before_the_panels_and_the_page_in_view_last() {
        let mut app = app(4);
        pick(&mut app, &[2, 3]);
        app.session.set_tool("page");
        app.run("layout.selectPage", json!({"page": 1})).unwrap();
        app.run("app.liquidRule", json!({"rule": "scale"})).unwrap();
        assert_eq!(rules(&app), [Scale, Off, Off, Off]);
        app.session.set_tool("selection");
        assert_eq!(target(&app), Some(RulePages::Pages(vec![2, 3])));
        app.ui.pages_selection = None;
        assert_eq!(target(&app), Some(RulePages::Pages(vec![crate::canvas::current_page(&app).unwrap_or(0)])));
    }

    #[test]
    fn a_selected_parent_and_the_page_tools_parent_page_take_the_rule() {
        let mut app = app(1);
        let id = parent(&app);
        crate::panels::pages::select_parent(&mut app, Some(id));
        app.run("app.liquidRule", json!({"rule": "scale"})).unwrap();
        assert_eq!(app.ui.status, "Liquid Page Rule: Scale, parent A-Parent.");
        app.run("layout.parents.edit", json!({"parent": id.0})).unwrap();
        app.session.set_tool("page");
        app.run("layout.selectParentPage", json!({"parent": id.0, "page": 0})).unwrap();
        assert_eq!(target(&app), Some(RulePages::ParentPage(id, 0)));
        app.run("app.liquidRule", json!({"rule": "reCenter"})).unwrap();
        assert_eq!(app.session.active().unwrap().doc.parents[0].pages[0].liquid, ReCenter);
        assert_eq!((rules(&app), checked_rules(&app)), (vec![Off], vec![ReCenter]));
    }

    #[test]
    fn based_on_parent_says_what_it_comes_down_to() {
        let mut app = app(2);
        let id = parent(&app);
        app.run("layout.pages.applyParent", json!({"pages": [1], "parent": null})).unwrap();
        app.run("liquid.pageRule", json!({"rule": "scale", "parent": id.0, "page": 0})).unwrap();
        let row = json!({"rule": "controlledByParent"});
        pick(&mut app, &[0]);
        assert_eq!(described(&app, &row).as_deref(), Some("Based on Parent (Scale)"), "before the page has the rule, too");
        app.run("liquid.pageRule", json!({"rule": "controlledByParent"})).unwrap();
        assert_eq!(rules(&app), [ControlledByParent; 2]);
        let d = app.session.active().unwrap().doc.clone();
        assert_eq!(shown("en", &d, SpreadRef::Doc(0), 0), "Based on Parent (Scale)");
        assert_eq!(shown("en", &d, SpreadRef::Doc(1), 0), "Based on Parent (no parent page)");
        pick(&mut app, &[0, 1]);
        assert_eq!(described(&app, &row), None, "the pages follow different rules");
        assert_eq!(described(&app, &json!({"rule": "scale"})), None);
    }

    #[test]
    fn the_menu_and_the_pickers_have_the_same_rules_in_the_same_order() {
        let mut rows = Vec::new();
        let layout = crate::menus::menu_tree().into_iter().find(|(name, _)| *name == "Layout").unwrap().1;
        for item in &layout {
            let crate::menus::Item::Sub(name, children) = item else { continue };
            if name != "Liquid Layout" {
                continue;
            }
            rows.extend(children.iter().filter_map(|row| match row {
                crate::menus::Item::Cmd { label, id, params, .. } if id == "app.liquidRule" => Some((rule_of(params).unwrap(), label.clone())),
                _ => None,
            }));
        }
        assert_eq!(rows, LIQUID_RULES.map(|rule| (rule, label(rule).to_owned())));
    }

    #[test]
    fn without_a_document_the_command_is_disabled_and_refused() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        assert!(!crate::menus::menu_enabled(&app, "app.liquidRule"));
        assert!(app.run("app.liquidRule", json!({"rule": "scale"})).is_err());
        assert!(checked_rules(&app).is_empty());
        let mut app = self::app(1);
        assert!(app.run("app.liquidRule", json!({"rule": "stretch"})).is_err());
        assert!(app.run("app.liquidRule", json!({})).is_err());
        assert_eq!(rules(&app), [Off]);
    }
}
