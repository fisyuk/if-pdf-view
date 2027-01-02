//! The builder of a window: the widgets made of declared content and what they run, the focus, the fields
//! half typed, the root of a panel. It knows nothing of the session and of what stands around it in this
//! crate.
//! What is View's own it takes as a parameter ([`content::Kinds`]).

pub mod content;
pub mod fields;
pub mod focus;
pub mod hold;
pub mod key_events;
pub mod panel_root;
pub mod picture;
pub mod second_press;
pub mod shown;
