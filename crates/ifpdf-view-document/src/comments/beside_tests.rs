//! Tests of the comments beside a PDF.

use ifpdf_host::Cancel;
use ifpdf_model::Object;

use super::beside::{Beside, BesideForm, Refusal, StatusGiven, VersionOf, read_beside};
use super::{
    COMMENTS, CommentDate, CommentKind, NAME, State, Status, TEXT, TEXTS, Written, fdf, read,
};
use crate::Document;
use crate::testing::{ReviewForm, ReviewRow, ReviewText, comments_pdf, review};

const FORMS: [(ReviewForm, BesideForm); 2] = [
    (ReviewForm::Fdf, BesideForm::Fdf),
    (ReviewForm::Xfdf, BesideForm::Xfdf),
];

/// The PDF and the files beside it, each read as its form.
fn beside(pdf: &[u8], files: &[(BesideForm, &[u8])]) -> Vec<Result<Beside, Refusal>> {
    let document = Document::open(pdf.to_vec()).expect("the PDF opens");
    let cancel = Cancel::new();
    let own = read(&document, &cancel).expect("nobody stops it");
    read_beside(&document, &own, files, &cancel).expect("nobody stops it")
}

fn one(pdf: &[u8], form: BesideForm, bytes: &[u8]) -> Result<Beside, Refusal> {
    beside(pdf, &[(form, bytes)]).remove(0)
}

fn status(state: State, who: &str) -> Option<Status> {
    Some(Status {
        state,
        author: Some(who.to_owned()),
    })
}


fn rows() -> Vec<ReviewRow> {
    let new = ReviewRow::new;
    vec![
        ReviewRow {
            flags: 28,
            date: "D:20260106091300+01'00'".into(),
            ..new("Text", "n1", "Anna", "The red is too dark.")
        },
        new("Text", "r1", "Boris", "Which red?").to("n1"),
        ReviewRow {
            style: ReviewText::Rich,
            ..new("Text", "r2", "Anna", "The one of the logo.").to("r1")
        },
        ReviewRow::status("s1", "Anna", "Accepted", "n1"),
        ReviewRow::status("s2", "Boris", "Rejected", "s1"),
        ReviewRow {
            rect: [100.0, 200.0, 110.0, 210.0],
            style: ReviewText::Rich,
            ..new("Caret", "c1", "Boris", "новый\ntext")
        },
        ReviewRow {
            rect: [60.0, 198.0, 100.0, 212.0],
            group: true,
            ..new("StrikeOut", "c2", "Nobody", "Not shown").to("c1")
        },
        ReviewRow {
            page: Some(1),
            subject: "Approved".into(),
            ..new("Stamp", "p1", "", "")
        },
        ReviewRow {
            page: Some(1),
            file: "fixes.docx".into(),
            style: ReviewText::Words,
            ..new("FileAttachment", "f1", "Carl", "See the file")
        },
        ReviewRow {
            flags: 6,
            ..new("Square", "h1", "", "Hidden")
        },
        // On paper alone.
        ReviewRow {
            page: Some(1),
            flags: 36,
            rect: [1000.0, 1000.0, 1100.0, 1050.0],
            date: "2026-12-26T14:02:00Z".into(),
            ..new("Square", "o1", "", "Off")
        },
        ReviewRow {
            page: Some(1),
            flags: 0,
            ..new("Text", "", "A & B&nbsp;C", "あ & (b\n]end <i>c</i>")
        },
        ReviewRow {
            page: Some(7),
            ..new("Text", "e1", "", "Elsewhere")
        },
        ReviewRow {
            page: None,
            ..new("Text", "u1", "", "No page")
        },
        ReviewRow {
            page: Some(-1),
            ..new("Text", "u2", "", "Before the first")
        },
    ]
}


#[test]
fn both_forms_give_the_comments_of_a_review() {
    let page = [0.0, 0.0, 400.0, 300.0];
    let note = [20.0, 240.0, 40.0, 260.0];
    let date = Written::Date(CommentDate {
        year: 2026,
        month: 1,
        day: 6,
        hour: 9,
        minute: 13,
        second: 0,
        offset: Some(60),
    });
    let written = Written::Words("2026-12-26T14:02:00Z".into());
    // Page, kind, place, author, text, date, whether it prints, attached file, status, replies.
    let expected = [
        (
            (1, CommentKind::Note, note, "Anna", "The red is too dark."),
            (Some(date), true, None, status(State::Rejected, "Boris")),
            vec!["Which red?", "The one of the logo."],
        ),
        (
            (
                1,
                CommentKind::Insertion,
                [60.0, 198.0, 110.0, 212.0],
                "Boris",
                "новый\ntext",
            ),
            (None, true, None, None),
            vec![],
        ),
        (
            (2, CommentKind::Stamp, note, "", "Approved"),
            (None, true, None, None),
            vec![],
        ),
        (
            (2, CommentKind::Attachment, note, "Carl", "See the file"),
            (None, true, Some("fixes.docx"), None),
            vec![],
        ),
        (
            (2, CommentKind::Rectangle, page, "", "Off"),
            (Some(written), true, None, None),
            vec![],
        ),
        (
            (
                2,
                CommentKind::Note,
                note,
                "A & B&nbsp;C",
                "あ & (b\n]end <i>c</i>",
            ),
            (None, false, None, None),
            vec![],
        ),
        // Of the FDF alone, which can refer to one without a name.
        (
            (2, CommentKind::Note, note, "", "Parent"),
            (None, true, None, None),
            vec!["Answer"],
        ),
    ];
    for (written, form) in FORMS {
        let mut rows = rows();
        let mut expected = expected.to_vec();
        if form == BesideForm::Fdf {
            let on_two = |row| ReviewRow {
                page: Some(1),
                ..row
            };
            rows.push(on_two(ReviewRow::new("Text", "", "", "Parent")));
            rows.push(on_two(ReviewRow::new("Text", "", "", "Answer").to("#15")));
        } else {
            expected.pop();
        }
        let file = review(written, &rows, None);
        let read = one(&comments_pdf(), form, &file).expect("it is read");
        let found: Vec<_> = (read.items.iter())
            .map(|item| {
                assert_eq!(item.reply_to, None);
                let c = &item.comment;
                (
                    (
                        c.page,
                        c.kind,
                        c.place,
                        c.author.as_deref().unwrap_or_default(),
                        c.text.as_str(),
                    ),
                    (
                        c.date.clone(),
                        c.prints,
                        c.attachment.as_deref(),
                        c.status.clone(),
                    ),
                    c.replies.iter().map(|r| r.text.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(found, expected, "{form:?}");
        assert_eq!((read.elsewhere, read.unread), (1, 2), "{form:?}");
        assert_eq!((read.damaged, read.cut), (None, false), "{form:?}");
    }
}

/// The place counts every item of the file, listed or not.
#[test]
fn a_comment_is_the_nth_of_its_file() {
    let file = |annots, objects: [&str; 4]| {
        fdf_of(annots, objects.into_iter().map(|o| o.as_bytes().to_vec()))
    };
    let objects = [
        "(nothing)",
        "<< /Type /Annot /Subtype /Text /Page 7 /Rect [0 0 9 9] /Contents (Elsewhere) >>",
        "<< /Type /Annot /Subtype /Text /Page 0 /Rect [0 0 9 9] /Contents (Third) >>",
        "<< /Type /Annot /Subtype /Popup /Page 0 /Rect [0 0 9 9] >>",
    ];
    let xfdf = xfdf_of(
        "<text rect='0,0,9,9'/><text page='7' rect='0,0,9,9'><contents>Elsewhere</contents></text>\
         <text page='0' rect='0,0,9,9'><contents>Third</contents></text>",
    );
    let cases = [
        (BesideForm::Xfdf, xfdf.into_bytes(), 3),
        (BesideForm::Fdf, file("2 0 R 3 0 R 4 0 R", objects), 3),
        (BesideForm::Fdf, file("5 0 R 5 0 R 3 0 R 4 0 R", objects), 4),
    ];
    for (form, bytes, nth) in cases {
        let read = one(&comments_pdf(), form, &bytes).expect("it is read");
        let found: Vec<_> = (read.items.iter())
            .map(|item| (item.comment.text.as_str(), item.nth))
            .collect();
        assert_eq!(found, [("Third", nth)], "{form:?}");
    }
}

/// What is told of a comment or a reply, for the prefixes.
type Told = (usize, CommentKind, Option<String>, String);

fn told(beside: &Beside) -> Vec<Told> {
    let mut told = Vec::new();
    for item in &beside.items {
        let c = &item.comment;
        told.push((c.page, c.kind, c.author.clone(), c.text.clone()));
        let replies = c.replies.iter();
        told.extend(replies.map(|r| (c.page, r.kind, r.author.clone(), r.text.clone())));
    }
    told
}

/// a file cut anywhere gives nothing that the whole one has not, and says that it is cut.
#[test]
fn a_file_cut_short_says_so() {
    let document = Document::open(comments_pdf()).expect("the PDF opens");
    let cancel = Cancel::new();
    let own = read(&document, &cancel).expect("nobody stops it");
    for (written, form) in FORMS {
        let file = review(written, &rows(), Some(["01", "02"]));
        let read = |bytes: &[u8]| {
            read_beside(&document, &own, &[(form, bytes)], &cancel)
                .expect("nobody stops it")
                .remove(0)
        };
        let whole = read(&file).expect("it is read");
        for end in 0..file.len() {
            let Ok(part) = read(&file[..end]) else {
                continue;
            };
            let mut left = told(&whole);
            for one in told(&part) {
                let at = left.iter().position(|other| *other == one);
                let at = at.unwrap_or_else(|| panic!("{form:?}, {end}: {one:?}"));
                left.swap_remove(at);
            }
            let says = part.damaged.is_some() || part.cut || part.unread > whole.unread;
            assert!(part == whole || says, "{form:?}, {end}: {part:?}");
        }
    }
}

/// An FDF file of the `objects`, numbered from 2, and of the list `annots`.
fn fdf_of(annots: &str, objects: impl Iterator<Item = Vec<u8>>) -> Vec<u8> {
    let mut out = format!("%FDF-1.2\n1 0 obj << /FDF << /Annots [{annots}] >> >> endobj\n");
    out.push_str("trailer << /Root 1 0 R >>\n");
    let mut out = out.into_bytes();
    for (index, object) in objects.enumerate() {
        out.extend(format!("{} 0 obj ", index + 2).into_bytes());
        out.extend(object);
        out.extend(b" endobj\n");
    }
    out
}

fn refs(count: usize) -> String {
    (2..2 + count).map(|n| format!("{n} 0 R ")).collect()
}

/// neither names, references, strings nor values shared by many make the reading long or large.
#[test]
fn what_many_share_is_bounded() {
    let pdf = comments_pdf();
    let note = || b"<< /Subtype /Text /Page 0 /Contents (One) >>".to_vec();
    let file = fdf_of(&"2 0 R ".repeat(100_000), std::iter::once(note()));
    let named = one(&pdf, BesideForm::Fdf, &file).expect("it is read");
    assert_eq!((named.items.len(), named.cut), (1, false));

    let mut shared = b"(\xEF\xBB\xBF".to_vec();
    shared.extend("\u{2026}".repeat((1 << 20) / 3).as_bytes());
    shared.push(b')');
    let text = COMMENTS + 2;
    let one_of = || {
        format!("<< /Subtype /Text /Page 0 /Contents {text} 0 R /T {text} 0 R /NM {text} 0 R >>")
            .into_bytes()
    };
    let objects = (0..COMMENTS).map(|_| one_of()).chain([shared]);
    let strings = one(&pdf, BesideForm::Fdf, &fdf_of(&refs(COMMENTS), objects)).expect("read");
    // The bound of all texts ends it: whole strings would reach that of the copies far sooner.
    let each = TEXT + 6 * NAME;
    assert!(strings.cut && (strings.items.len() + 1) * each >= TEXTS);
    for item in &strings.items {
        assert_eq!(item.comment.text, "\u{2026}".repeat(TEXT / 3));
        let author = item.comment.author.as_deref();
        assert_eq!(author, Some("\u{2026}".repeat(NAME).as_str()));
        assert_eq!(item.comment.name, None);
    }

    // None of these is listed, so the bound on the strings taken alone can cut the file.
    const HIDDEN: usize = 600;
    let long = format!("({})", "a".repeat(TEXT + 1)).into_bytes();
    let hidden = format!(
        "<< /Subtype /Text /Page 0 /F 2 /Contents {} 0 R >>",
        HIDDEN + 2
    );
    let objects = (0..HIDDEN)
        .map(|_| hidden.clone().into_bytes())
        .chain([long]);
    let hidden = one(&pdf, BesideForm::Fdf, &fdf_of(&refs(HIDDEN), objects)).expect("read");
    assert_eq!((hidden.items.len(), hidden.cut), (0, true));

    // The array stands where a rectangle does, and in the file specification they share.
    const FILES: usize = 50;
    let array = format!("[{}]", "0 ".repeat(900_000)).into_bytes();
    let (files, numbers) = (FILES + 2, FILES + 3);
    let attached = format!(
        "<< /Subtype /FileAttachment /Page 0 /Rect {numbers} 0 R /FS {files} 0 R /Contents (A) >>"
    );
    let objects = (0..FILES).map(|_| attached.clone().into_bytes()).chain([
        format!("<< /UF (fixes.docx) /EF {numbers} 0 R /F {numbers} 0 R >>").into_bytes(),
        array,
    ]);
    let file = fdf_of(&refs(FILES), objects);
    let brought = fdf::read(&file, &Cancel::new()).expect("nobody stops it");
    let made = brought
        .expect("it is read")
        .pages
        .remove(&0)
        .expect("page 1")
        .annots;
    assert_eq!(made.len(), FILES);
    for item in &made {
        let dict = item.as_dict().expect("a dictionary");
        assert_eq!(dict.get(b"Rect"), Some(&Object::Bool(false)));
        let file = dict.get(b"FS").and_then(Object::as_dict);
        let file = file.expect("a file specification");
        assert!(
            file.iter()
                .all(|(_, value)| !matches!(value, Object::Array(_)))
        );
    }
    let listed = one(&pdf, BesideForm::Fdf, &file).expect("it is read");
    assert_eq!(listed.items.len(), FILES);
    for item in &listed.items {
        assert_eq!(item.comment.place, [0.0, 0.0, 400.0, 300.0]);
        assert_eq!(item.comment.attachment.as_deref(), Some("fixes.docx"));
    }
}

fn xfdf_of(annots: &str) -> String {
    format!("<xfdf><annots>{annots}</annots></xfdf>")
}

/// the count, the nesting and what has no end.
#[test]
fn a_foreign_file_ends_soon() {
    let pdf = comments_pdf();
    let xfdf = |text: String| one(&pdf, BesideForm::Xfdf, text.as_bytes());
    let fdf = |bytes: Vec<u8>| one(&pdf, BesideForm::Fdf, &bytes).expect("it is read");

    let hidden = xfdf_of(&"<ink page=\"0\" flags=\"hidden\"/>".repeat(250_000));
    let hidden = xfdf(hidden).expect("it is read");
    assert_eq!((hidden.items.len(), hidden.cut), (0, true));
    let many = xfdf(xfdf_of(&"<ink page=\"0\"/>".repeat(21_000))).expect("it is read");
    assert_eq!((many.items.len(), many.cut), (COMMENTS, true));

    // The one that is too deep is lost alone.
    const DEEP: usize = 100_000;
    let whole = "<text page=\"0\"><contents>Whole</contents></text>";
    let deep = format!(
        "<text page=\"0\"><contents-richtext>{}{}</contents-richtext></text>{whole}",
        "<b>".repeat(DEEP),
        "</b>".repeat(DEEP)
    );
    let deep = xfdf(xfdf_of(&deep)).expect("it is read");
    let whole = b"<< /Subtype /Text /Page 0 /Contents (Whole) >>".to_vec();
    let nested = format!(
        "<< /Subtype /Text /Page 0 /X {}{} >>",
        "[".repeat(DEEP),
        "]".repeat(DEEP)
    );
    let nested = fdf(fdf_of(&refs(2), [nested.into_bytes(), whole].into_iter()));
    for read in [deep, nested] {
        assert_eq!((read.items.len(), read.unread, read.damaged), (1, 1, None));
        assert_eq!(read.items[0].comment.text, "Whole");
    }

    // Each entity is ten of the one before.
    let entities: String = (1..=10)
        .map(|n| format!("<!ENTITY e{n} \"{}\">", format!("&e{};", n - 1).repeat(10)))
        .collect();
    let grows = xfdf(format!(
        "<!DOCTYPE xfdf [<!ENTITY e0 \"ha\">{entities}]>{}",
        xfdf_of("<text page=\"0\" title=\"&e10;\"><contents>&e10;</contents></text>")
    ))
    .expect("it is read");
    let comment = &grows.items[0].comment;
    assert_eq!(comment.text, "&e10;");
    assert_eq!(comment.author.as_deref(), Some("&e10;"));

    const MANY: usize = 10_000;
    for endless in ["<< /Length 9 >> stream\nabc", "<< /T (abc >>"] {
        let objects = (0..MANY).map(|_| endless.as_bytes().to_vec());
        assert!(fdf(fdf_of("", objects)).damaged.is_some(), "{endless}");
    }

    let utf16: Vec<u8> = (xfdf_of("").encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let utf16 = [b"\xFF\xFE".as_slice(), &utf16].concat();
    let encoding = one(&pdf, BesideForm::Xfdf, &utf16);
    assert_eq!(encoding.err(), Some(Refusal::Encoding));
    let locked =
        b"%FDF-1.2\n1 0 obj << /FDF << >> >> endobj trailer << /Root 1 0 R /Encrypt << >> >>";
    let encrypted = one(&pdf, BesideForm::Fdf, locked);
    assert_eq!(encrypted.err(), Some(Refusal::Encrypted));
}


fn table() -> Vec<ReviewRow> {
    let new = ReviewRow::new;
    vec![
        ReviewRow {
            date: "D:20260106091300+01'00'".into(),
            ..new("Text", "n1", "Anna", "The red is too dark.")
        },
        new("Text", "r1", "Boris", "Which red?").to("n1"),
        ReviewRow::status("s1", "Carl", "Accepted", "n1"),
        new("Caret", "c1", "Boris", "new words"),
        ReviewRow {
            group: true,
            ..new("StrikeOut", "c2", "Boris", "").to("c1")
        },
        new("Square", "q1", "Anna", "Too big"),
        ReviewRow {
            page: Some(1),
            file: "old.docx".into(),
            ..new("FileAttachment", "f1", "Carl", "See the file")
        },
        ReviewRow {
            page: Some(1),
            ..new("Text", "", "Anna", "No name")
        },
    ]
}


fn listed(beside: &Beside) -> Vec<&str> {
    let texts = beside.items.iter().map(|item| item.comment.text.as_str());
    texts.collect()
}

/// what the PDF or the file before has is counted, and nothing else.
#[test]
fn what_is_there_already_is_counted() {
    let pdf = review(ReviewForm::Pdf, &table(), None);
    for (written, form) in FORMS {
        let read = |change: &dyn Fn(&mut Vec<ReviewRow>)| {
            let mut rows = table();
            change(&mut rows);
            one(&pdf, form, &review(written, &rows, None)).expect("it is read")
        };
        let same = read(&|_| {});
        assert_eq!(
            (listed(&same), same.repeated),
            (vec!["No name"], 4),
            "{form:?}"
        );

        let three = read(&|rows| {
            rows[2].state = "Rejected";
            rows[5].text = "Too small".into();
            rows.push(ReviewRow::new("Text", "x1", "Dora", "And this?").to("c1"));
        });
        let texts = vec!["The red is too dark.", "new words", "Too small", "No name"];
        assert_eq!((listed(&three), three.repeated), (texts, 1), "{form:?}");

        let moved = read(&|rows| {
            rows[3].rect[0] -= 20.0;
            rows[5].rect = rows[5].rect.map(|side| side + 0.5);
            rows[6].file = "new.docx".into();
        });
        let texts = vec!["new words", "See the file", "No name"];
        assert_eq!((listed(&moved), moved.repeated), (texts, 2), "{form:?}");
    }


    let files = FORMS.map(|(written, form)| (form, review(written, &table(), None)));
    let files = files
        .each_ref()
        .map(|(form, bytes)| (*form, bytes.as_slice()));
    let empty = review(ReviewForm::Pdf, &[], None);
    let read = beside(&empty, &files);
    let [Ok(first), Ok(second)] = read.as_slice() else {
        panic!("{read:?}");
    };
    assert_eq!((first.items.len(), first.repeated), (5, 0));
    assert_eq!((listed(second), second.repeated), (vec!["No name"], 4));
}

/// a parent that only the PDF has.
#[test]
fn a_file_answers_the_comments_of_the_pdf() {
    let mut rows = table();
    // A reply without a name, which nothing can point to, and a status given to it.
    let nameless = format!("#{}", rows.len());
    rows.push(ReviewRow::new("Text", "", "Boris", "Of no name").to("n1"));
    rows.push(ReviewRow::status("s2", "Carl", "Accepted", &nameless));
    let pdf = review(ReviewForm::Pdf, &rows, None);
    for (written, form) in FORMS {
        let read =
            |rows: &[ReviewRow]| one(&pdf, form, &review(written, rows, None)).expect("it is read");
        let state = ReviewRow::status;
        let answers = read(&[
            ReviewRow::new("Text", "x1", "Dora", "Answer").to("n1"),
            ReviewRow::new("Text", "x2", "Dora", "To the reply").to("r1"),
            state("x3", "Dora", "Rejected", "s1"),
            state("x4", "Emil", "None", "x3"),
            state("x5", "Dora", "Completed", "c2"),
            state("x6", "Dora", "Accepted", "r1"),
            state("x7", "Dora", "Accepted", "nobody"),
            state("x8", "Dora", "Rejected", "s2"),
        ]);
        let numbers: Vec<_> = answers.items.iter().map(|item| item.reply_to).collect();
        assert_eq!(numbers, [Some(1), Some(1)], "{form:?}");
        let given = |comment, reply: Option<&str>, state, author: &str| StatusGiven {
            comment,
            reply: reply.map(str::to_owned),
            state,
            author: Some(author.to_owned()),
        };
        let statuses = [
            given(1, None, None, "Emil"),
            given(1, Some("r1"), Some(State::Accepted), "Dora"),
            given(2, None, Some(State::Completed), "Dora"),
        ];
        assert_eq!(answers.statuses, statuses, "{form:?}");
        assert_eq!((answers.statuses_unplaced, answers.repeated), (2, 0));

        let known = read(&[state("x1", "Carl", "Accepted", "n1")]);
        assert_eq!((known.statuses.len(), known.repeated), (0, 1), "{form:?}");
    }
}

/// which version of the PDF a file was made for.
#[test]
fn a_file_of_another_version_is_told() {
    let rows = table();
    for (own, theirs, version) in [
        (Some(["01A0", "02"]), Some(["01A0", "02"]), VersionOf::Same),
        (Some(["01A0", "02"]), Some(["01A0", "03"]), VersionOf::Other),
        (
            Some(["01A0", "02"]),
            Some(["04", "02"]),
            VersionOf::OtherPdf,
        ),
        (Some(["01A0", "02"]), None, VersionOf::Unknown),
        (None, Some(["01A0", "02"]), VersionOf::Unknown),
    ] {
        let pdf = review(ReviewForm::Pdf, &rows, own);
        for (written, form) in FORMS {
            let read = one(&pdf, form, &review(written, &rows, theirs)).expect("it is read");
            assert_eq!(read.version, version, "{form:?}, {own:?}, {theirs:?}");
        }
    }
}
