//! Linux: who converts to a display. On Wayland alone, and there
//! `Nobody` only in a session of GNOME: another desktop can describe an output as plainly while it
//! converts by a profile.

use super::Converts;

/// The named primaries and curves of the color protocol, version 1 (`color-management-v1.xml` of
/// wayland-protocols, `wp_color_manager_v1`, the enums `primaries` and `transfer_function`).
const SRGB: u32 = 1;
const CURVE_GAMMA22: u32 = 2;
const CURVE_SRGB: u32 = 9;
const CURVE_PQ: u32 = 11;

/// What the system answered of a display.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Answer<'a> {
    /// The compositor described the output; not on X11, nor without the color protocol.
    pub(super) described: bool,
    /// The names of the description's primaries and curve; none for one given by numbers or a profile.
    pub(super) primaries: Option<u32>,
    pub(super) curve: Option<u32>,
    /// `XDG_CURRENT_DESKTOP`.
    pub(super) desktop: &'a str,
    /// The color service has a device for the output's connector, on, of this person.
    pub(super) device: bool,
}

/// Who converts.
pub(super) fn choice(answer: Answer<'_>) -> Converts {
    let plain =
        answer.primaries == Some(SRGB) && matches!(answer.curve, Some(CURVE_GAMMA22 | CURVE_SRGB));
    match answer {
        Answer {
            described: false, ..
        } => Converts::Unknown,
        Answer {
            curve: Some(CURVE_PQ),
            ..
        } => Converts::System { hdr: true },
        _ if !plain => Converts::System { hdr: false },
        _ if answer.device && gnome(answer.desktop) => Converts::Nobody,
        _ => Converts::Unknown,
    }
}

/// Whether `desktop` is GNOME's own. A desktop built on it names itself first, `Budgie:GNOME`
/// (<https://bugs.launchpad.net/ubuntu/+source/lubuntu-default-settings/+bug/2036098/comments/9>), and
/// may convert by itself.
fn gnome(desktop: &str) -> bool {
    desktop
        .split(':')
        .all(|name| ["GNOME", "ubuntu"].contains(&name))
}

#[cfg(target_os = "linux")]
mod compositor;
#[cfg(target_os = "linux")]
mod service;

/// What answers a look: the descriptions of the outputs (`compositor`), and where the compositor may
/// leave the conversion to the program, the color service (`service`). Both ask `reader` for a look at
/// a change.
#[cfg(target_os = "linux")]
pub(super) fn watch(
    reader: &super::Reader,
) -> impl FnMut(&str) -> Vec<super::ScreenColor> + Send + use<> {
    let compositor = compositor::Compositor::new(reader);
    let mut service = service::Service::new(reader);
    move |language| ask(&compositor, &mut service, language)
}

#[cfg(target_os = "linux")]
fn ask(
    compositor: &compositor::Compositor,
    service: &mut service::Service,
    language: &str,
) -> Vec<super::ScreenColor> {
    use super::ScreenColor;
    let Some(outputs) = compositor.outputs() else {
        let unknown = choice(Answer::default());
        return vec![ScreenColor::new(super::EVERY.to_string(), unknown, None)];
    };
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let choice = |output: &compositor::Output, device| {
        choice(Answer {
            described: output.described,
            primaries: output.primaries,
            curve: output.curve,
            desktop: &desktop,
            device,
        })
    };
    // Asked only where its answer decides: another desktop does not use the service.
    let decides = (outputs.iter()).any(|output| choice(output, true) == Converts::Nobody);
    let devices = match decides {
        true => service.devices(),
        false => Vec::new(),
    };
    let read = |output: compositor::Output| {
        let device = (devices.iter()).find(|device| device.connector == output.name);
        let converts = choice(&output, device.is_some());
        let named = (device.and_then(|device| device.profile.as_ref()))
            .filter(|_| converts == Converts::Nobody);
        let read = named.map(|named| super::file(&named.file));
        // It is there and stays closed: a sandbox shows no folder of the system's own profiles.
        let unread = (named.zip(read.as_ref())).filter(|(_, read)| read.is_err());
        let unread = unread.map(|(named, _)| ifpdf_view_commands::display::DisplayProfile {
            name: super::clean(&named.title)
                .or_else(|| super::clean(&named.stem()))
                .unwrap_or_default(),
            made: named.made,
        });
        let profile = named.zip(read).map(|(named, read)| {
            let bytes = read?;
            super::profile(bytes, language, Some(&named.stem()), named.made)
        });
        ScreenColor {
            unread,
            ..ScreenColor::new(output.name, converts, profile)
        }
    };
    outputs.into_iter().map(read).collect()
}
