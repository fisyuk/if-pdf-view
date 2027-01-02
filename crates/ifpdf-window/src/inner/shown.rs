//! What is set in place in the widgets a content was made of ([`Shows`]), and the blank by which two
//! contents are told to differ in nothing else ([`blank`]).

use ifpdf_program::Invocation;
use ifpdf_program::content::{Content, Control, Graph, SettingNote, Text};
use ifpdf_program::picture::PanelPicture;
use ifpdf_program::texts::Texts;
use ifpdf_ui::amount::Typed;
use ifpdf_ui::combo_box::ComboBox;
use ifpdf_ui::elided::Elided;
use ifpdf_ui::facts::Cells;
use ifpdf_ui::given::Given;
use ifpdf_ui::graph::GraphView;
use ifpdf_ui::menu_bar::Row;
use ifpdf_ui::rows::Rows;
use ifpdf_ui::slider::Slider;
use ifpdf_ui::tip::Tip;
use masonry::core::{Widget, WidgetMut};
use masonry::widgets::Label;

use ifpdf_ui::main_button::{MainButton, Says};

use crate::inner::content::{self, Kinds, drawing, picked, text};
use crate::inner::picture::PictureView;

/// A text set in place: a row's values in columns, a note or the note behind an amount's mark.
pub enum Shows {
    Cells(Vec<String>, bool),
    Note(String),
    Tip(String),
    /// The slider's place and its value as a text.
    Slider(f64, String),
    /// An extension's picture and its name.
    Picture(PanelPicture, String),
    /// The number of a long list's rows and their height; the rows come later, as they are asked for.
    Rows(u32, f64, bool),
    /// A graph's line and marks.
    Graph(Graph),
    /// A choice's words and its list's rows.
    Pick(String, Vec<Row>),
    /// The value of a text of several lines.
    Lines(String),
    /// What a main button says.
    Main(Says),
    /// What a kind of the program's own shows.
    Own(Given),
}

/// Sets a row's values, the text of a note, a tip or a choice, or what a program's own kind shows
/// ([`Kinds`]) in place.
pub fn show(mut widget: WidgetMut<'_, dyn Widget>, kinds: &Kinds, now: Shows) {
    match now {
        Shows::Cells(texts, original) => {
            Cells::set(&mut widget.downcast::<Cells>(), texts, original);
        }
        Shows::Note(text) => {
            // On a line one text high it is an `Elided`.
            if let Some(mut cut) = widget.try_downcast::<Elided>() {
                return Elided::set_text(&mut cut, text);
            }
            Label::set_text(&mut widget.downcast::<Label>(), text);
        }
        Shows::Tip(text) => Tip::set(&mut widget.downcast::<Tip>(), text),
        Shows::Slider(at, text) => {
            Slider::set(&mut widget.downcast::<Slider>(), at, text);
        }
        Shows::Picture(now, name) => {
            PictureView::set(&mut widget.downcast::<PictureView>(), &now, name);
        }
        Shows::Rows(count, height, apart) => {
            Rows::set(&mut widget.downcast::<Rows>(), count, (height, apart));
        }
        Shows::Graph(now) => {
            GraphView::set(&mut widget.downcast::<GraphView>(), drawing(&now));
        }
        Shows::Pick(given, rows) => {
            ComboBox::show_chosen(&mut widget.downcast::<ComboBox>(), given, rows);
        }
        Shows::Lines(given) => Typed::set_given(&mut widget.downcast::<Typed>(), &given),
        Shows::Main(says) => MainButton::set(&mut widget.downcast::<MainButton>(), says),
        Shows::Own(now) => (kinds.show)(widget, &now),
    }
}

/// The texts of a content's values, notes, tips and choices and of a program's own kinds
/// ([`Kinds`]), in the order its widgets are made.
pub fn shows(texts: &Texts, kinds: &Kinds, item: &Content, out: &mut Vec<Shows>) {
    match item {
        Content::Cells {
            texts: cells,
            original,
        } => {
            let cells = cells.iter().map(|cell| text(texts, cell));
            out.push(Shows::Cells(cells.collect(), *original));
        }
        Content::MainButton {
            label,
            enabled,
            tip,
            ..
        } => {
            let says = content::main_says(texts, label, tip.as_ref(), *enabled);
            out.push(Shows::Main(says));
        }
        Content::Under { text, .. } => shows(texts, kinds, text, out),
        Content::Note(note) | Content::Warning(note) => {
            out.push(Shows::Note(text(texts, note)));
        }
        Content::Heading { tip, right, .. } => {
            out.extend(tip.iter().map(|tip| Shows::Tip(text(texts, tip))));
            out.extend((right.iter()).map(|right| Shows::Note(text(texts, right))));
        }
        Content::Amount { tip, .. } => {
            out.extend(tip.iter().map(|tip| Shows::Tip(text(texts, tip))));
        }
        Content::Slider { at, text, .. } => {
            let text = content::text(texts, text);
            out.push(Shows::Slider(*at, text.clone()));
            out.push(Shows::Note(text));
        }
        Content::Rail { at, text, .. } => {
            out.push(Shows::Slider(*at, content::text(texts, text)));
        }
        Content::Picture(shown) => {
            out.push(Shows::Picture(shown.clone(), text(texts, &shown.name)));
        }
        Content::Rows(list) => out.push(Shows::Rows(list.count, list.height, list.apart)),
        Content::Lines { value, .. } => out.push(Shows::Lines(value.clone())),
        Content::Stepped { amount, .. } => shows(texts, kinds, amount, out),
        Content::Graph(graph) => out.push(Shows::Graph(graph.clone())),
        Content::Pick {
            options, chosen, ..
        } => {
            let (given, rows) = picked(texts, options, *chosen);
            out.push(Shows::Pick(given, rows));
        }
        Content::Controls(controls) => {
            for control in controls {
                if let Control::Pick {
                    options, chosen, ..
                } = control
                {
                    let (given, rows) = picked(texts, options, *chosen);
                    out.push(Shows::Pick(given, rows));
                }
            }
        }
        // The control's before the note, as `content::build` binds them.
        Content::Setting { control, note, .. } => {
            shows(texts, kinds, control, out);
            let under = note.iter().map(|note| text(texts, note.text()));
            out.extend(under.map(Shows::Note));
        }
        Content::Group {
            side,
            folded,
            content,
            ..
        } => {
            side.iter().for_each(|side| shows(texts, kinds, side, out));
            // Folded, its content has no widgets.
            if !*folded {
                shows(texts, kinds, content, out);
            }
        }
        Content::Line(first, second) => {
            shows(texts, kinds, first, out);
            shows(texts, kinds, second, out);
        }
        Content::List(items) | Content::Row { items, .. } => {
            for item in items {
                shows(texts, kinds, item, out);
            }
        }
        Content::Sortable { rows, .. } => {
            for row in rows {
                shows(texts, kinds, row, out);
            }
        }
        Content::Own(own) => (kinds.shows)(texts, own, out),
        _ => {}
    }
}

/// A content with its values', notes' and tips' texts, its choices' chosen options and what a
/// program's own kinds show ([`Kinds`]) blanked: equal blanks differ only in those.
pub fn blank(kinds: &Kinds, item: &Content) -> Content {
    let none = || Text::Plain(String::new());
    let mut out = item.clone();
    match &mut out {
        Content::Cells {
            texts: cells,
            original,
        } => {
            cells.fill(none());
            *original = false;
        }
        Content::MainButton {
            label,
            enabled,
            tip,
            ..
        } => (*label, *enabled, *tip) = (none(), false, None),
        Content::Under { text, .. } => **text = blank(kinds, text),
        Content::Note(note)
        | Content::Warning(note)
        | Content::Amount {
            tip: Some(note), ..
        } => *note = none(),
        Content::Heading { tip, right, .. } => {
            for text in tip.iter_mut().chain(right) {
                *text = none();
            }
        }
        Content::Slider { at, text, .. } | Content::Rail { at, text, .. } => {
            (*at, *text) = (0.0, none());
        }
        // Its panel and its own name are what its widget is.
        Content::Picture(shown) => {
            (shown.image, shown.ratio, shown.name) = (None, 0.0, none());
        }
        // Its panel and its own name are what the list is.
        Content::Rows(list) => {
            (list.count, list.height, list.apart, list.show) = (0, 0.0, false, None);
            (list.keys, list.moved) = (Vec::new(), None);
            list.rows.clear();
        }
        Content::Stepped { amount, .. } => **amount = blank(kinds, amount),
        Content::Pick { chosen, .. } => *chosen = 0,
        Content::Controls(controls) => {
            for control in controls {
                if let Control::Pick { chosen, .. } = control {
                    *chosen = 0;
                }
            }
        }
        // What its command is told at the key is the typed text.
        Content::Lines {
            value,
            run,
            key,
            focus,
            ..
        } => {
            value.clear();
            *run = without(run, key);
            // A wish, granted once where it is first given: the window above grants it.
            *focus = false;
        }
        Content::Setting { control, note, .. } => {
            **control = blank(kinds, control);
            // In a panel each kind is a line under the control.
            *note = note.take().map(|_| SettingNote::InSight(none()));
        }
        // Not what its widget is made of: the part shown, the names, what the marks run.
        Content::Graph(graph) => {
            graph.line.clear();
            graph.dots.clear();
            graph.lines.iter_mut().for_each(|line| line.at.clear());
            for mark in &mut graph.marks {
                (mark.at, mark.least, mark.most, mark.shown) = ([0.0; 2], 0.0, 0.0, false);
            }
        }
        Content::Group { side, content, .. } => {
            for part in side.iter_mut().chain([content]) {
                **part = blank(kinds, part);
            }
        }
        Content::Line(first, second) => {
            for part in [first, second] {
                **part = blank(kinds, part);
            }
        }
        Content::List(items) | Content::Row { items, .. } => {
            for item in items.iter_mut() {
                *item = blank(kinds, item);
            }
        }
        Content::Sortable { rows, .. } => {
            for row in rows.iter_mut() {
                *row = blank(kinds, row);
            }
        }
        Content::Own(own) => *own = (kinds.blank)(own),
        _ => {}
    }
    out
}

/// `run` without its setting `key`, the one a field tells its text at.
pub fn without(run: &Invocation, key: &str) -> Invocation {
    let mut run = run.clone();
    if let Some(settings) = run.settings.as_object_mut() {
        settings.remove(key);
    }
    run
}
