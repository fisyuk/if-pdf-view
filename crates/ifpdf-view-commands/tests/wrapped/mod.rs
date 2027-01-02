//! A toy of a format that gives a PDF: a file `.wrapped` is eight
//! leading bytes and a PDF behind them, each byte of it inverted, for a file with a PDF's header is
//! never one of another format. A second format, `.asked`, is asked about a PDF's file and gives that
//! file back. A test says by [`Switches`] what the making does in place of that. Its command
//! [`REMAKE`] keeps its settings as the extension's and asks to make the documents anew.

#![allow(dead_code, reason = "each crate that takes it in uses a part of it")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ifpdf_view_commands::GuestMaker;
use ifpdf_view_extension as wire;
use serde_json::{Value, json};

pub const REMAKE: &str = "sample.remake";
const START: [u8; 8] = *b"WRAPPED\n";
/// What one call of `give` takes.
const PART: usize = 64 << 10;
const TABLE: &str = "\
command-sample-remake = Make Anew
    .description = Makes its documents anew.
error-sample-torn = The sample is torn at { $n }.
sample-remark = Remark { $n }.
";

/// The wrapped file of `pdf`.
pub fn wrap(pdf: &[u8]) -> Vec<u8> {
    let inverted = pdf.iter().map(|byte| !byte);
    START.into_iter().chain(inverted).collect()
}

type Answer = Result<wire::Response, wire::Failure>;
pub type Making = Arc<dyn Fn(&mut dyn wire::Reach) -> Answer + Send + Sync>;

#[derive(Default)]
pub struct Switches {
    /// The making in place of the toy's own.
    pub making: Mutex<Option<Making>>,
    /// The makings that began, and the questions about a PDF.
    pub made: AtomicUsize,
    pub asked: AtomicUsize,
    /// The question fails.
    pub fails: AtomicBool,
    /// The next instance to go panics as it does.
    pub breaks: AtomicBool,
    /// The settings the toy's own making was told.
    pub settings: Mutex<Option<Value>>,
    /// Each document shown: the window and whether it is the one before made anew.
    pub opened: Mutex<Vec<(u64, bool)>>,
}

impl Switches {
    pub fn makes(&self, making: impl Fn(&mut dyn wire::Reach) -> Answer + Send + Sync + 'static) {
        *self.making.lock().unwrap() = Some(Arc::new(making));
    }
}

/// `pdf` given in parts, with `remarks`.
pub fn give(reach: &mut dyn wire::Reach, pdf: &[u8], remarks: Vec<wire::Remark>) -> Answer {
    for part in pdf.chunks(PART) {
        reach.give(part)?;
    }
    Ok(wire::Response::Made {
        remarks,
        about: None,
    })
}

/// A remark of `level`: the toy's own words with the number `n`.
pub fn told(level: wire::Level, n: usize) -> wire::Remark {
    wire::Remark {
        level,
        text: remark("n", n),
        places: Vec::new(),
        asks: false,
    }
}

/// A remark's text, the toy's own words with the argument `name`.
pub fn remark(name: &str, n: usize) -> wire::Text {
    wire::Text::Message {
        key: "sample-remark".to_string(),
        args: vec![(name.to_string(), n.to_string())],
    }
}

/// What the extension's settings are to it.
pub fn settings(reach: &mut dyn wire::Reach) -> Result<Value, wire::Failure> {
    match reach.ask(wire::Query::Settings)? {
        wire::Answer::Settings(settings) => Ok(settings),
        _ => panic!("the settings"),
    }
}

pub fn maker(switches: &Arc<Switches>) -> GuestMaker {
    let switches = Arc::clone(switches);
    Arc::new(move || Box::new(Toy(Arc::clone(&switches))))
}

struct Toy(Arc<Switches>);

impl Drop for Toy {
    fn drop(&mut self) {
        if self.0.breaks.swap(false, Ordering::SeqCst) {
            panic!("the maker's end breaks");
        }
    }
}

impl wire::Guest for Toy {
    fn declare(&self) -> wire::Declaration {
        let format = |id: &str, name: &str, start: Option<&[u8]>, from_pdf| wire::FormatDecl {
            id: format!("sample.{id}"),
            name: name.to_string(),
            extensions: vec![id.to_string()],
            starts: (start.into_iter())
                .map(|bytes| wire::Start {
                    at: 0,
                    bytes: bytes.to_vec(),
                })
                .collect(),
            gives: wire::Gives::Pdf {
                from_pdf,
                lines: false,
            },
            turns: false,
        };
        wire::Declaration {
            about: wire::About {
                id: "sample".to_string(),
                version: "1.0.0".to_string(),
                author: "Test".to_string(),
                ..Default::default()
            },
            formats: vec![
                format("wrapped", "Wrapped PDF", Some(&START), false),
                format("asked", "Asked PDF", None, true),
            ],
            commands: vec![wire::CommandDecl {
                id: REMAKE.to_string(),
                settings: json!({
                    "type": "object",
                    "properties": { "takes": {}, "tint": {}, "spot": {}, "double": {} },
                }),
                output: json!({ "type": "object" }),
                ..Default::default()
            }],
            texts: vec![wire::TextTable {
                language: "en".to_string(),
                ftl: TABLE.to_string(),
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn wire::Reach, request: wire::Request) -> Answer {
        let whole = |reach: &mut dyn wire::Reach, length: u64| -> Result<Vec<u8>, wire::Failure> {
            let mut bytes = Vec::new();
            while (bytes.len() as u64) < length {
                let left = length - bytes.len() as u64;
                let part = u32::try_from(left.min(PART as u64)).expect("a part's length");
                bytes.extend(reach.read(0, bytes.len() as u64, part)?);
            }
            Ok(bytes)
        };
        match request {
            wire::Request::TakesPdf { format, .. } => {
                self.0.asked.fetch_add(1, Ordering::SeqCst);
                assert_eq!(format, "sample.asked", "the other is asked about no PDF");
                if self.0.fails.load(Ordering::SeqCst) {
                    return Err(wire::Failure::new("sample.torn").arg("n", 1));
                }
                let settings = settings(reach)?;
                Ok(wire::Response::TakesPdf(
                    settings == json!({ "takes": true }),
                ))
            }
            wire::Request::Make { format, length, .. } => {
                self.0.made.fetch_add(1, Ordering::SeqCst);
                let making = self.0.making.lock().unwrap().clone();
                if let Some(making) = making {
                    return making(reach);
                }
                *self.0.settings.lock().unwrap() = Some(settings(reach)?);
                let mut bytes = whole(reach, length)?;
                if format == "sample.wrapped" {
                    bytes.drain(..START.len());
                    bytes.iter_mut().for_each(|byte| *byte = !*byte);
                }
                give(reach, &bytes, Vec::new())
            }
            wire::Request::Run { settings, .. } => {
                reach.ask(wire::Query::Save { settings })?;
                Ok(wire::Response::Ran {
                    output: json!({}),
                    effects: vec![wire::Effect::Remake],
                })
            }
            wire::Request::Opened { window, again } => {
                self.0.opened.lock().unwrap().push((window, again));
                Ok(wire::Response::Done)
            }
            _ => Ok(wire::Response::Done),
        }
    }
}
