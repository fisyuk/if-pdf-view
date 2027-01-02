//! A gray command dims its button: a panel, a tool and a program give their buttons without
//! knowing what the program holds back, and a live one that runs nothing would be pressed in vain.

use std::sync::Arc;

use ifpdf_view_commands::{CHECK_PICK, Content, Invocation, Session, TOOL_PICK, Tag, TreeNode};

/// A walk to every button in a content, wherever content holds content. The kinds that hold none are
/// named, so that the compiler asks about a new one.
macro_rules! walk {
    ($name:ident, $content:ty, $enabled:ty) => {
        fn $name(content: $content, button: &mut dyn FnMut(&Invocation, $enabled)) {
            match content {
                Content::Button { run, enabled, .. }
                | Content::MainButton { run, enabled, .. }
                | Content::Press { run, enabled, .. } => button(run, enabled),
                Content::List(items)
                | Content::Row { items, .. }
                | Content::Sortable { rows: items, .. } => {
                    for item in items {
                        $name(item, button);
                    }
                }
                Content::Parts {
                    head, items, foot, ..
                } => {
                    for item in head.into_iter().chain(items).chain(foot) {
                        $name(item, button);
                    }
                }
                Content::Bar {
                    needed,
                    last,
                    under,
                } => {
                    for item in needed.into_iter().chain(under) {
                        $name(item, button);
                    }
                    if let Some(last) = last {
                        $name(last, button);
                    }
                }
                Content::Tree(nodes) => {
                    let mut levels = vec![nodes];
                    while let Some(nodes) = levels.pop() {
                        for TreeNode { content, children } in nodes {
                            $name(content, button);
                            levels.push(children);
                        }
                    }
                }
                Content::Rows(list) => {
                    let ifpdf_view_commands::PanelRows { rows, .. } = list;
                    for (_, row) in rows {
                        if let Some(row) = row {
                            $name(row, button);
                        }
                    }
                }
                Content::Group { side, content, .. } => {
                    if let Some(side) = side {
                        $name(side, button);
                    }
                    $name(content, button);
                }
                Content::Line(one, other) => {
                    $name(one, button);
                    $name(other, button);
                }
                Content::Tipped { remove: held, .. } | Content::Colors { before: held, .. } => {
                    if let Some(held) = held {
                        $name(held, button);
                    }
                }
                Content::Stepped { amount: held, .. }
                | Content::Under { text: held, .. }
                | Content::Setting { control: held, .. } => $name(held, button),
                Content::Label(_)
                | Content::Value { .. }
                | Content::Toggle { .. }
                | Content::TwoLines { .. }
                | Content::Controls(_)
                | Content::Field { .. }
                | Content::Lines { .. }
                | Content::Picture(_)
                | Content::Slider { .. }
                | Content::Rail { .. }
                | Content::Swatch { .. }
                | Content::Heading { .. }
                | Content::Middle(_)
                | Content::Name(_)
                | Content::Detail { .. }
                | Content::Buttons { .. }
                | Content::Eye { .. }
                | Content::Fold { .. }
                | Content::Mark { .. }
                | Content::Swatches { .. }
                | Content::Cells { .. }
                | Content::Rule
                | Content::Part { .. }
                | Content::Note(_)
                | Content::Whole(_)
                | Content::Warning(_)
                | Content::Facts { .. }
                | Content::Choice { .. }
                | Content::Palette(_)
                | Content::Tool { .. }
                | Content::Amount { .. }
                | Content::Count { .. }
                | Content::Graph(_)
                | Content::Pick { .. }
                | Content::Entry { .. }
                | Content::Link { .. }
                | Content::Explained { .. }
                | Content::Own(_) => {}
            }
        }
    };
}

walk!(see, &Content, &bool);
walk!(change, &mut Content, &mut bool);

/// Whether what `run` runs is gray: its command, or the tool it puts in hand.
fn is_gray(session: &Session, run: &Invocation) -> bool {
    if run.id == TOOL_PICK.as_str() || run.id == CHECK_PICK.as_str() {
        let picked = run.settings.get("id").and_then(|id| id.as_str());
        return picked.is_some_and(|id| session.gray(id));
    }
    session.gray(&run.id)
}

/// Turns off the buttons of what is gray in `parts`, and turns none on.
pub(crate) fn dim<'a>(session: &Session, parts: impl IntoIterator<Item = &'a mut Content>) {
    for part in parts {
        change(part, &mut |run, enabled| {
            *enabled = *enabled && !is_gray(session, run);
        });
    }
}

/// The same in the boxes beside the found things, which are copied only where something turns off.
pub(crate) fn dim_tags(session: &Session, tags: Option<Arc<[Tag]>>) -> Option<Arc<[Tag]>> {
    let tags = tags?;
    let mut turns = false;
    for tag in &*tags {
        see(&tag.rows, &mut |run, enabled| {
            turns |= *enabled && is_gray(session, run);
        });
    }
    if !turns {
        return Some(tags);
    }
    let mut tags = tags.to_vec();
    dim(session, tags.iter_mut().map(|tag| &mut tag.rows));
    Some(tags.into())
}
