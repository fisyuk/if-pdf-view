//! An extension that gives the gauge made-up sizes, for the tests alone.
//! Its words say that they are a test's.

use std::sync::{Arc, Mutex};

use ifpdf_view_extension::{
    About, CommandDecl, Content, Declaration, Effect, Estimate, Failure, GivenSize, Guest,
    Invocation, Reach, Request, Response, SizeTab, SizeTable, SizeValue, Text, TextTable,
};
use serde_json::{Value, json};

/// The giver's id.
pub const GIVER: &str = "test.sizes";
/// Chooses a tab of its sizes: `{"tab": "first"}` or `"second"`.
pub const TAB: &str = "test.tab";
/// Opens the document of the size [`SMALL`], at [`ADDRESS`].
pub const DOCUMENT: &str = "test.document";
pub const ADDRESS: &str = "https://example.com/test-size";

/// Its sizes: 2 mm by a small x, with a document's line; 2 mm by figures; a mark of 5 mm; and in
/// the second tab 1/16 of an inch.
pub const SMALL: &str = "test-small";
pub const FIGURES: &str = "test-figures";
pub const MARK: &str = "test-mark";
pub const INCH: &str = "test-inch";

const ENGLISH: &str = "\
test-sizes = Test sizes
test-tab-first = Test tab one
test-tab-second = Test tab two
test-small = Test text
test-figures = Test figures
test-mark = Test mark
test-inch = Test panel
test-measured-x = Test: a small x
test-measured-figures = Test: a figure
test-measured-mark = Test: the whole mark
test-document-link = Test document, page 1
test-document-line = Made up for a test
";
const RUSSIAN: &str = "\
test-sizes = Размеры теста
test-tab-first = Вкладка теста один
test-tab-second = Вкладка теста два
test-small = Текст теста
test-figures = Цифры теста
test-mark = Знак теста
test-inch = Панель теста с названием длиннее всех, до края узкого окна
test-measured-x = Тест: строчная x
test-measured-figures = Тест: цифра
test-measured-mark = Тест: знак целиком
test-document-link = Документ теста, страница 1
test-document-line = Выдумано для теста
";

/// Which size was told to be the one in effect, by window, in the order it was told.
pub type Told = Arc<Mutex<Vec<(u64, Option<String>)>>>;

struct Giver {
    told: Told,
    tab: usize,
}

/// What makes the giver, for the registrar; it writes down what it is told in `told`.
pub fn giver(told: &Told) -> impl Fn() -> Box<dyn Guest> + Send + Sync + 'static {
    let told = Arc::clone(told);
    move || {
        Box::new(Giver {
            told: Arc::clone(&told),
            tab: 0,
        })
    }
}

fn key(id: &str) -> Text {
    Text::Key(id.to_string())
}

fn run(id: &str, settings: Value) -> Invocation {
    Invocation {
        id: id.to_string(),
        settings,
    }
}

fn size(id: &str, size: SizeValue, estimate: Estimate, measured: &str) -> GivenSize {
    GivenSize {
        id: id.to_string(),
        name: key(id),
        size,
        estimate,
        measured: key(measured),
        about: Vec::new(),
    }
}

/// A tab: its id and its sizes.
type Tab = (&'static str, Vec<GivenSize>);

fn tabs() -> [Tab; 2] {
    let line = vec![
        Content::Link {
            label: key("test-document-link"),
            tip: Text::Plain(ADDRESS.to_string()),
            run: run(DOCUMENT, json!({})),
        },
        Content::Label(key("test-document-line")),
    ];
    let small = size(
        SMALL,
        SizeValue::Mm(2.0),
        Estimate::SmallX,
        "test-measured-x",
    );
    let first = vec![
        GivenSize {
            about: line,
            ..small
        },
        size(
            FIGURES,
            SizeValue::Mm(2.0),
            Estimate::Both,
            "test-measured-figures",
        ),
        size(
            MARK,
            SizeValue::Mm(5.0),
            Estimate::None,
            "test-measured-mark",
        ),
    ];
    let inch = size(
        INCH,
        SizeValue::Sixteenths(1),
        Estimate::Both,
        "test-measured-figures",
    );
    [("first", first), ("second", vec![inch])]
}

impl Guest for Giver {
    fn declare(&self) -> Declaration {
        let table = |language: &str, ftl: &str| TextTable {
            language: language.to_string(),
            ftl: ftl.to_string(),
        };
        let command = |id: &str, properties: Value| CommandDecl {
            id: id.to_string(),
            settings: json!({ "type": "object", "properties": properties }),
            output: json!({ "type": "object" }),
            ..CommandDecl::default()
        };
        Declaration {
            about: About {
                id: GIVER.to_string(),
                version: "1.0".to_string(),
                author: "A test".to_string(),
                name: "test-sizes".to_string(),
                about: "test-sizes".to_string(),
            },
            commands: vec![
                command(TAB, json!({ "tab": { "type": "string" } })),
                command(DOCUMENT, json!({})),
            ],
            texts: vec![table("en", ENGLISH), table("ru", RUSSIAN)],
            sizes: true,
            ..Declaration::default()
        }
    }

    fn handle(&mut self, _: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        let tab_of = |of: &dyn Fn(&Tab) -> bool| tabs().iter().position(of);
        Ok(match request {
            Request::Run {
                command, settings, ..
            } if command == TAB => {
                let asked = settings["tab"].as_str().unwrap_or_default();
                self.tab = tab_of(&|(id, _)| *id == asked).ok_or_else(|| {
                    Failure::new("command.settings")
                        .arg("id", TAB)
                        .arg("reason", "no such tab")
                })?;
                Response::Output(json!({}))
            }
            Request::Run { command, .. } if command == DOCUMENT => Response::Ran {
                output: json!({}),
                effects: vec![Effect::Browse {
                    address: ADDRESS.to_string(),
                }],
            },
            Request::Sizes => {
                let tabs = tabs().into_iter().map(|(id, rows)| SizeTab {
                    id: id.to_string(),
                    name: key(&format!("test-tab-{id}")),
                    choose: run(TAB, json!({ "tab": id })),
                    rows,
                });
                Response::Sizes(SizeTable {
                    tabs: tabs.collect(),
                    chosen: self.tab,
                })
            }
            // The tab of the size taken is the one shown.
            Request::SizeTaken { window, id } => {
                if let Some(id) = &id
                    && let Some(tab) = tab_of(&|(_, rows)| rows.iter().any(|row| row.id == *id))
                {
                    self.tab = tab;
                }
                if let Ok(mut told) = self.told.lock() {
                    told.push((window, id));
                }
                Response::Done
            }
            _ => Response::Done,
        })
    }
}
