//! An outside extension as its loader brings it, without a sandbox:
//! what it says and what View says to it goes through the JSON of the interface, the bytes of a
//! file and of its plates as they are.

use ifpdf_view_commands::Origin;
use ifpdf_view_extension::STOPPED;
use ifpdf_view_extension::{Answer, Declaration, Failure, Guest, Query, Reach, Request, Response};
use serde::{Serialize, de::DeserializeOwned};

/// A guest of `origin` as View has it: one from outside is known by its JSON alone.
pub fn of(origin: Origin, guest: Box<dyn Guest>) -> Box<dyn Guest> {
    match origin {
        Origin::Outside => Box::new(Crossing(guest)),
        Origin::BuiltIn | Origin::Module => guest,
    }
}

/// `value` written as JSON and read back, or why that failed.
fn cross<T: Serialize + DeserializeOwned>(value: &T) -> Result<T, String> {
    let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

/// The guest whose calls cross.
struct Crossing(Box<dyn Guest>);

impl Guest for Crossing {
    fn declare(&self) -> Declaration {
        cross(&self.0.declare()).expect("the declaration crosses")
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        let stopped = |reason: String| Failure::new(STOPPED).arg("reason", reason);
        let request = cross(&request).map_err(stopped)?;
        match self.0.handle(&mut Across(reach), request) {
            Ok(response) => cross(&response).map_err(stopped),
            Err(failure) => Err(cross(&failure).map_err(stopped)?),
        }
    }
}

/// What View answers the guest. A query or an answer that does not cross is the guest's to know: it
/// goes on.
struct Across<'a>(&'a mut dyn Reach);

impl Reach for Across<'_> {
    fn ask(&mut self, query: Query) -> Result<Answer, Failure> {
        let query = cross(&query).map_err(failed)?;
        let answer = self.0.ask(query).map_err(told)?;
        cross(&answer).map_err(failed)
    }

    fn read(&mut self, file: u32, at: u64, length: u32) -> Result<Vec<u8>, Failure> {
        self.0.read(file, at, length).map_err(told)
    }

    fn plate(&mut self, ink: u32, samples: Vec<u8>) -> Result<(), Failure> {
        self.0.plate(ink, samples).map_err(told)
    }
}

fn failed(reason: String) -> Failure {
    Failure::new("extension.failed").arg("reason", reason)
}

/// A failure of View's, crossed.
fn told(failure: Failure) -> Failure {
    cross(&failure).unwrap_or_else(failed)
}
