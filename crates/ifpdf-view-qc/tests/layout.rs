



use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_model::{Bytes, Document, Limits};
use ifpdf_view_document::testing::{LAYOUT_CHAIN, LayoutKeys, LayoutSheet, layout_pdf};
use ifpdf_view_qc::layout::{
    Bleed, Bound, Grid, Kind, Layout, LayoutNote, MAX_DEPTH, MAX_TEXT, Node, Property, keys,
    read_layout,
};

const PER_MM: f64 = 72.0 / 25.4;

// The chain of page 2 is deeper than the reader's bound.
const _: () = assert!(LAYOUT_CHAIN > MAX_DEPTH);

fn sheet() -> LayoutSheet {
    layout_pdf(&LayoutKeys {
        layout: keys::LAYOUT,
        data: keys::DATA,
        class: keys::CLASS,
        content_flag: keys::CONTENT_FLAG,
        param: keys::PARAM,
        param_name: keys::PARAM_NAME,
        item: keys::ITEM,
        graphic: keys::GRAPHIC,
        trim_size: keys::TRIM_SIZE,
        margins: keys::MARGINS,
        editor: keys::EDITOR,
        properties: keys::PROPERTIES,
        name: keys::NAME,
        alias: keys::ALIAS,
        die_shape: keys::DIE_SHAPE,
        die_trim: keys::DIE_TRIM,
        bleed: keys::BLEED,
        page: keys::PAGE,
        time_stamp: keys::TIME_STAMP,
        object_name: keys::OBJECT_NAME,
        grid: keys::GRID,
        count: keys::COUNT,
        link: keys::LINK,
        address: keys::ADDRESS,
    })
}

/// The census as the session asks it, then the reader.
fn read(bytes: &[u8], page: u32) -> Layout {
    let document =
        Document::open(Bytes::from(bytes.to_vec()), &Limits::default()).expect("the file opens");
    let mut request = ifpdf_info::Request::default();
    request.forms = true;
    request.forms_hidden = true;
    let report =
        ifpdf_info::info_request(&document, &request, &Cancel::new()).expect("the census runs");
    let forms = report.data.forms.unwrap_or_default();
    read_layout(&document, &forms, page, &Cancel::new()).expect("not canceled")
}

/// A point through a matrix.
fn apply(m: [f64; 6], [x, y]: [f64; 2]) -> [f64; 2] {
    [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
}

/// A node's translation.
fn at(node: &Node) -> [f64; 2] {
    [node.matrix[4], node.matrix[5]]
}

fn forms_at(nodes: &[Node]) -> Vec<([u32; 2], [f64; 2])> {
    nodes.iter().map(|n| (n.form, at(n))).collect()
}

/// the tree of page 1 against the sheet as written: reading order, folding, kinds, grids,
/// names, the nesting under a group placed twice, a turned box and every property.
#[test]
fn t1_the_written_sheet() {
    let sheet = sheet();
    let id = |name| sheet.id(name);
    let layout = read(&sheet.bytes, 1);
    assert!(layout.has_data);
    assert_eq!(layout.notes, Vec::new());
    // by top, then left, whatever the painting order or the objects.
    assert_eq!(
        forms_at(&layout.roots),
        vec![
            (id("mark"), [900.0, 770.0]),
            (id("block"), [50.0, 450.0]),
            (id("loose"), [700.0, 700.0]),
            (id("group_two"), [500.0, 450.0]),
            (id("group_two"), [500.0, 100.0]),
            (id("mark"), [20.0, 20.0]),
        ]
    );
    let [mark, block, loose, two_upper, two_lower, mark_lower] = layout.roots.as_slice() else {
        panic!("six roots");
    };
    // A form placed twice under the page beside other items is no copy.
    for mark in [mark, mark_lower] {
        assert_eq!(
            (mark.kind, &mark.name, &mark.grid),
            (Kind::Form, &None, &None)
        );
        assert_eq!(mark.properties, None);
    }
    assert_eq!(loose.kind, Kind::Item);
    assert_eq!(loose.name.as_deref(), Some("Loose content"));
    // An item and its content fold into one group.
    assert_eq!(
        (block.kind, block.name.as_deref()),
        (Kind::Group, Some("Block one"))
    );
    assert_eq!(block.grid, None);
    assert_eq!(
        forms_at(&block.children),
        vec![
            (id("column_group"), [70.0, 550.0]),
            (id("stagger_wrapper"), [70.0, 470.0])
        ]
    );
    let [column, stagger] = block.children.as_slice() else {
        panic!("two children");
    };
    // Three distinct copy forms of one content name: reading order, the grid data's count.
    assert_eq!(column.kind, Kind::Group);
    let three = Grid {
        across: Some(1),
        down: Some(3),
        copies: 3,
    };
    assert_eq!(column.grid, Some(three));
    let copies: Vec<_> = (column.children.iter())
        .map(|n| (n.kind, n.name.as_deref(), n.form, n.children.len()))
        .collect();
    assert_eq!(
        copies,
        vec![
            (Kind::Copy, Some("Column 1"), id("k1"), 0),
            (Kind::Copy, Some("Column 2"), id("k2"), 0),
            (Kind::Copy, Some("Column 3"), id("k3"), 0),
        ]
    );
    // The turned copy: its /BBox corners through the matrix the sheet composes.
    let turned = &column.children[1];
    let matrix = [0.0, 1.0, -1.0, 0.0, 60.0 + 70.0, 70.0 + 550.0];
    let corners = [[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]].map(|p| apply(matrix, p));
    for (got, want) in turned.corners.iter().zip(corners) {
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
            "{got:?}"
        );
    }
    assert_eq!(turned.rotation(), (90.0, false));
    let size = turned.size();
    assert!((size[0] - 60.0).abs() < 1e-9 && (size[1] - 40.0).abs() < 1e-9);
    let p = turned.properties.as_ref().expect("the copy's data");
    assert_eq!(
        (p.bleed, p.die_shape.as_deref()),
        (Some(Bleed::Raw(3)), Some("Ellipse"))
    );
    assert_eq!(p.content_name.as_deref(), Some("Column label"));
    // Four copies of one bare form staggered: no lattice.
    assert_eq!(stagger.kind, Kind::Form);
    let four = Grid {
        across: None,
        down: None,
        copies: 4,
    };
    assert_eq!(stagger.grid, Some(four));
    let stagger_form = id("stagger");
    assert_eq!(
        forms_at(&stagger.children),
        [
            [110.0, 485.0],
            [190.0, 485.0],
            [70.0, 470.0],
            [150.0, 470.0]
        ]
        .map(|p| (stagger_form, p))
    );
    assert!(
        stagger
            .children
            .iter()
            .all(|n| n.kind == Kind::Copy && n.name.is_none())
    );
    // A group form placed twice: each placement holds its own six stations, 3 × 2.
    for (two, [x, y]) in [(two_upper, [500.0, 450.0]), (two_lower, [500.0, 100.0])] {
        assert_eq!(
            (two.kind, two.name.as_deref()),
            (Kind::Group, Some("Second group"))
        );
        let six = Grid {
            across: Some(3),
            down: Some(2),
            copies: 6,
        };
        assert_eq!(two.grid, Some(six));
        let want: Vec<_> = [
            [10.0, 55.0],
            [75.0, 55.0],
            [140.0, 55.0],
            [10.0, 10.0],
            [75.0, 10.0],
        ]
        .into_iter()
        .chain([[140.0, 10.0]])
        .map(|[a, b]| (id("station"), [x + a, y + b]))
        .collect();
        assert_eq!(forms_at(&two.children), want);
        for copy in &two.children {
            assert_eq!(
                (copy.kind, copy.name.as_deref()),
                (Kind::Copy, Some("Label one"))
            );
            // Nothing else folds: the artwork under a copy is a node.
            assert_eq!(forms_at(&copy.children), vec![(id("art"), at(copy))]);
            assert_eq!(copy.children[0].kind, Kind::Form);
        }
    }

    let p = two_upper.children[0]
        .properties
        .as_ref()
        .expect("the station's data");
    assert_eq!(p.name.as_deref(), Some("Label one"));
    assert_eq!(p.alias.as_deref(), Some("L"));
    assert_eq!(p.content_name.as_deref(), Some("Station L"));
    assert_eq!(p.object_name, None);
    assert_eq!(p.die_shape.as_deref(), Some(keys::DIE_TRIM));
    assert_eq!((p.page, p.time_stamp), (Some(1), Some(-12345)));
    assert_eq!(p.bleed, Some(Bleed::Mm(2.75)));
    assert_eq!(p.source_file.as_deref(), Some("label one.pdf"));
    // Height then width in mm as written; width then height in points as read: the box 50 × 30.
    let [w, h] = p.trim_size.expect("the trim size");
    assert!((w - 17.638889 * PER_MM).abs() < 1e-9 && (h - 10.583333 * PER_MM).abs() < 1e-9);
    assert!((w - 50.0).abs() < 1e-3 && (h - 30.0).abs() < 1e-3);
    let margins = p.margins.as_ref().expect("the margins");
    let texts: Vec<&str> = margins.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(texts, ["f#6.4375", "f#2.75", "f#-3.8125", "f#.625"]);
    assert_eq!(
        margins.each_ref().map(|n| n.value),
        [6.4375, 2.75, -3.8125, 0.625]
    );
    let group = two_upper.properties.as_ref().expect("the group's data");
    assert_eq!(group.object_name.as_deref(), Some("Second group"));
}

/// The deepest level of `node`, itself 1.
fn depth(node: &Node) -> usize {
    1 + node.children.iter().map(depth).max().unwrap_or(0)
}

/// each property of a wrong type, an item with no properties, a long name, a deep nesting
/// and a grid count that does not match the copies give notes naming them; the page is read.
#[test]
fn t2_broken_data() {
    let sheet = sheet();
    let layout = read(&sheet.bytes, 2);
    let broken = sheet.id("broken");
    let mut want: Vec<LayoutNote> = [
        Property::Name,
        Property::Alias,
        Property::ContentName,
        Property::ObjectName,
        Property::TrimSize,
        Property::Margins,
        Property::Bleed,
        Property::DieShape,
        Property::Page,
        Property::TimeStamp,
        Property::SourceFile,
        Property::GridCount,
    ]
    .map(|property| LayoutNote::PropertyUnread {
        form: broken,
        property,
    })
    .to_vec();
    want.push(LayoutNote::Bound(Bound::Text {
        form: sheet.id("long_name"),
        property: Property::Name,
    }));
    want.push(LayoutNote::Bound(Bound::Depth));
    want.push(LayoutNote::PropertyUnread {
        form: sheet.id("counted"),
        property: Property::GridCount,
    });
    let mut got = layout.notes.clone();
    let key = |n: &LayoutNote| format!("{n:?}");
    got.sort_by_key(key);
    want.sort_by_key(key);
    assert_eq!(got, want);
    let find = |name| (layout.roots.iter()).find(|n| n.form == sheet.id(name));
    let bare = find("bare_item").expect("the bare item");
    assert_eq!((bare.kind, &bare.name), (Kind::Item, &None));
    let long = find("long_name").expect("the long name");
    assert_eq!(long.name.as_deref().map(str::len), Some(MAX_TEXT));
    let chain = find("chain").expect("the chain");
    assert_eq!(depth(chain), MAX_DEPTH);

    let counted = find("counted").expect("the counted wrapper");
    let lattice = (read(&sheet.bytes, 3).roots.iter())
        .find(|n| n.form == sheet.id("wrapper"))
        .and_then(|n| n.grid);
    assert!(lattice.is_some_and(|g| g.across.is_some()));
    assert_eq!(counted.grid, lattice);
}

/// a page without data: every node a form with no name; a bare grid found.
#[test]
fn t3_no_data() {
    let sheet = sheet();
    let layout = read(&sheet.bytes, 3);
    assert!(!layout.has_data);
    assert_eq!(layout.notes, Vec::new());
    assert_eq!(
        forms_at(&layout.roots),
        vec![
            (sheet.id("alone"), [200.0, 200.0]),
            (sheet.id("wrapper"), [10.0, 10.0])
        ]
    );
    let wrapper = &layout.roots[1];
    let six = Grid {
        across: Some(3),
        down: Some(2),
        copies: 6,
    };
    assert_eq!(wrapper.grid, Some(six));
    let cell = sheet.id("cell");
    let want: Vec<_> = [
        [10.0, 50.0],
        [50.0, 50.0],
        [90.0, 50.0],
        [10.0, 10.0],
        [50.0, 10.0],
    ]
    .into_iter()
    .chain([[90.0, 10.0]])
    .map(|p| (cell, p))
    .collect();
    assert_eq!(forms_at(&wrapper.children), want);
    let all = layout.roots.iter().chain(&wrapper.children);
    for node in all {
        assert!(node.name.is_none() && node.properties.is_none());
        let kind = if node.form == cell {
            Kind::Copy
        } else {
            Kind::Form
        };
        assert_eq!(node.kind, kind);
    }
}



#[test]
fn t4_l07() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/layout/l07.pdf");
    let bytes = std::fs::read(path).expect("the sample");
    let started = Instant::now();
    let layout = read(&bytes, 1);
    eprintln!(
        "the layout read in {:.2} s",
        started.elapsed().as_secs_f64()
    );
    assert_eq!(layout.notes, Vec::new());
    assert!(layout.has_data);
    assert_eq!(layout.roots.len(), 24);
    let mut names = Vec::new();
    for (i, group) in layout.roots.iter().enumerate() {
        assert_eq!(group.kind, Kind::Group);
        let grid = Grid {
            across: Some(5),
            down: Some(5),
            copies: 25,
        };
        assert_eq!(group.grid, Some(grid));
        let name = group.name.clone().expect("a group's name");
        let number = name
            .rsplit(' ')
            .next()
            .and_then(|n| n.parse::<usize>().ok());
        assert_eq!(number, Some(i + 1), "{name}");
        names.push(name);
        for copy in &group.children {
            assert_eq!(copy.kind, Kind::Copy);
            let p = copy.properties.as_ref().expect("a copy's data");
            assert_eq!(copy.name, p.name);
            assert!(copy.name.is_some());
            let [w, h] = p.trim_size.expect("the trim size");
            let [bw, bh] = copy.size();
            let mm = 0.01 * PER_MM;
            assert!(
                (w - bw).abs() < mm && (h - bh).abs() < mm,
                "{w} {h} {bw} {bh}"
            );
            assert_eq!(p.bleed, Some(Bleed::Mm(1.0)));
            assert_eq!(p.die_shape.as_deref(), Some(keys::DIE_TRIM));
            assert!(p.margins.is_some() && p.page.is_some() && p.time_stamp.is_some());
        }
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 24);
}
