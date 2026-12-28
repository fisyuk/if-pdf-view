//! The answers to the built-in guests' own questions:
//! native values of the types a guest shares with View, in `Arc`s, only what its rows read.

use ifpdf_view_browse::{CommentsAsk, CommentsRefusedAsk, GapsAsk, ProfilesAsk};
use ifpdf_view_codes::barcodes::CodesAsk;
use ifpdf_view_extension as wire;
use ifpdf_view_marks::ask::CoverageAsk;
use ifpdf_view_meter::OriginalsAsk;

use crate::session::{Session, WindowId};
use crate::{InfoState, View};

/// The answer to `question`; one of a type View does not know fails, which stops the guest.
pub(super) fn answer(
    id: &str,
    session: &Session,
    question: &wire::Native,
) -> Result<wire::Answer, wire::Failure> {
    if let Some(ask) = question.of::<CodesAsk>() {
        let CodesAsk::Frame(window) = *ask;
        let at = session.code_frame_at(WindowId(window));
        return Ok(wire::Answer::Native(wire::Native::new(at)));
    }
    if let Some(CoverageAsk(window)) = question.of::<CoverageAsk>() {
        let check = session.page_check(WindowId(*window));
        return Ok(wire::Answer::Native(wire::Native::new(check)));
    }
    if let Some(ProfilesAsk(window)) = question.of::<ProfilesAsk>() {
        let profiles = session.profiles_told(WindowId(*window));
        return Ok(wire::Answer::Native(wire::Native::new(profiles)));
    }
    if let Some(GapsAsk(window)) = question.of::<GapsAsk>() {
        let id = session.view(WindowId(*window)).and_then(View::document);
        let gaps: Vec<String> = match id.and_then(|id| session.file_info(id)) {
            Some(InfoState::Ready(info)) => info.gaps().collect(),
            _ => Vec::new(),
        };
        return Ok(wire::Answer::Native(wire::Native::new(gaps)));
    }
    if let Some(CommentsAsk(window)) = question.of::<CommentsAsk>() {
        let comments = session.comments_told(WindowId(*window));
        return Ok(wire::Answer::Native(wire::Native::new(comments)));
    }
    if let Some(CommentsRefusedAsk(window)) = question.of::<CommentsRefusedAsk>() {
        let refused = session.comments_refused(WindowId(*window));
        return Ok(wire::Answer::Native(wire::Native::new(refused)));
    }
    if let Some(OriginalsAsk(window)) = question.of::<OriginalsAsk>() {
        let originals = session.originals(WindowId(*window));
        return Ok(wire::Answer::Native(wire::Native::new(originals)));
    }
    Err(wire::Failure::new(wire::STOPPED)
        .arg("id", id)
        .arg("reason", "a native question of an unknown type"))
}
