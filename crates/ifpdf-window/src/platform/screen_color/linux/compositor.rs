//! What the Wayland compositor says of the color of each output,
//! over a connection of View's own: an error of the color protocol ends the connection it
//! came on, and on the windows' one that is the program.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::error::Error;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, Proxy as _, QueueHandle};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_output_v1::{
    self as color_output, WpColorManagementOutputV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    self as color_manager, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1::{
    self as information, WpImageDescriptionInfoV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{
    self as description, WpImageDescriptionV1,
};

use super::super::Reader;

/// The longest wait for the compositor's descriptions.
const LIMIT: Duration = Duration::from_secs(5);

/// The first version of `wl_output` that tells the connector's name, by which winit names a display.
const NAMED: u32 = 4;

/// An output and what its description says; see [`super::Answer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    /// The connector's name.
    pub(super) name: String,
    pub(super) described: bool,
    pub(super) primaries: Option<u32>,
    pub(super) curve: Option<u32>,
}

/// What the connection's thread told.
#[derive(Default)]
struct Told {
    /// The thread lives.
    runs: bool,
    /// Every output, once each is described; none before that and with no thread.
    outputs: Option<Vec<Output>>,
    /// The end of a thread is in the log: the next one, alike, is not.
    said: bool,
}

/// The compositor, asked on a thread that starts with the first look.
pub(super) struct Compositor {
    reader: Reader,
    told: Arc<(Mutex<Told>, Condvar)>,
}

fn lock(told: &Mutex<Told>) -> MutexGuard<'_, Told> {
    told.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Compositor {
    pub(super) fn new(reader: &Reader) -> Compositor {
        Compositor {
            reader: reader.clone(),
            told: Arc::default(),
        }
    }

    /// The outputs as they are described now; none without Wayland, without the color protocol, or if
    /// the compositor does not answer in time. A connection that ended is made again here alone.
    pub(super) fn outputs(&self) -> Option<Vec<Output>> {
        let mut told = lock(&self.told.0);
        if !told.runs {
            let (reader, shared) = (self.reader.clone(), self.told.clone());
            let spawned = std::thread::Builder::new()
                .name("display color outputs".to_string())
                .spawn(move || {
                    let Err(error) = follow(&reader, &shared);
                    let mut told = lock(&shared.0);
                    if !std::mem::replace(&mut told.said, true) {
                        tracing::info!(%error, "the compositor tells no colors of the displays");
                    }
                    (told.runs, told.outputs) = (false, None);
                    shared.1.notify_all();
                });
            told.runs = spawned.is_ok();
        }
        let waits = |told: &mut Told| told.runs && told.outputs.is_none();
        let waited = (self.told.1).wait_timeout_while(told, LIMIT, waits);
        let (told, _) = waited.unwrap_or_else(PoisonError::into_inner);
        told.outputs.clone()
    }
}

/// Follows the outputs until the connection ends: each change is put into `shared`, and `reader` asked
/// for a look.
fn follow(reader: &Reader, shared: &(Mutex<Told>, Condvar)) -> Result<Infallible, Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let mut events = connection.new_event_queue();
    let queue = events.handle();
    connection.display().get_registry(&queue, ());
    let mut session = Session::default();
    events.roundtrip(&mut session)?;
    let Some(manager) = session.manager.clone() else {
        return Err("no color protocol".into());
    };
    // Those told before the manager.
    for (&id, seen) in &mut session.outputs {
        seen.follow(id, &manager, &queue);
    }
    let mut last = None;
    loop {
        if let Some(now) = session.told()
            && last.as_ref() != Some(&now)
        {
            let mut told = lock(&shared.0);
            (told.outputs, told.said) = (Some(now.clone()), false);
            drop(told);
            shared.1.notify_all();
            reader.look();
            last = Some(now);
        }
        events.blocking_dispatch(&mut session)?;
    }
}

/// An output of the compositor.
struct Seen {
    output: WlOutput,
    name: Option<String>,
    /// Its color, from the first question on.
    color: Option<WpColorManagementOutputV1>,
    /// The number of its last question: an answer to an earlier one is let go.
    turn: u32,
    /// That question is not answered whole.
    asked: bool,
    described: bool,
    primaries: Option<u32>,
    curve: Option<u32>,
}

impl Seen {
    /// Asks for the description of the output `id` and has its changes told; once.
    fn follow(&mut self, id: u32, manager: &WpColorManagerV1, queue: &QueueHandle<Session>) {
        if self.color.is_none() {
            self.color = Some(manager.get_output(&self.output, queue, id));
            self.ask(id, queue);
        }
    }

    fn ask(&mut self, id: u32, queue: &QueueHandle<Session>) {
        let Some(color) = &self.color else {
            return;
        };
        self.turn = self.turn.wrapping_add(1);
        self.asked = true;
        self.described = false;
        (self.primaries, self.curve) = (None, None);
        color.get_image_description(queue, (id, self.turn));
    }
}

#[derive(Default)]
struct Session {
    /// By the number of the global.
    outputs: BTreeMap<u32, Seen>,
    manager: Option<WpColorManagerV1>,
}

impl Session {
    /// Every output, if all of them are named and described or refused.
    fn told(&self) -> Option<Vec<Output>> {
        let told = |seen: &Seen| {
            let name = seen.name.clone().filter(|_| !seen.asked)?;
            Some(Output {
                name,
                described: seen.described,
                primaries: seen.primaries,
                curve: seen.curve,
            })
        };
        self.outputs.values().map(told).collect()
    }

    /// The output that waits for the answer to the question `turn`.
    fn asked(&mut self, (id, turn): (u32, u32)) -> Option<&mut Seen> {
        (self.outputs.get_mut(&id)).filter(|seen| seen.asked && seen.turn == turn)
    }
}

impl Dispatch<WlRegistry, ()> for Session {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name: id,
                interface,
                version,
            } => {
                if interface == WlOutput::interface().name && version >= NAMED {
                    let mut seen = Seen {
                        output: registry.bind(id, NAMED, queue, id),
                        name: None,
                        color: None,
                        turn: 0,
                        asked: false,
                        described: false,
                        primaries: None,
                        curve: None,
                    };
                    if let Some(manager) = &state.manager {
                        seen.follow(id, manager, queue);
                    }
                    state.outputs.insert(id, seen);
                } else if interface == WpColorManagerV1::interface().name {
                    state.manager = Some(registry.bind(id, 1, queue, ()));
                }
            }
            wl_registry::Event::GlobalRemove { name: id } => {
                if let Some(seen) = state.outputs.remove(&id) {
                    if let Some(color) = seen.color {
                        color.destroy();
                    }
                    seen.output.release();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Session {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event
            && let Some(seen) = state.outputs.get_mut(id)
        {
            seen.name = Some(name);
        }
    }
}

/// What the manager supports is asked by one that makes descriptions.
impl Dispatch<WpColorManagerV1, ()> for Session {
    fn event(
        _: &mut Self,
        _: &WpColorManagerV1,
        _: color_manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpColorManagementOutputV1, u32> for Session {
    fn event(
        state: &mut Self,
        _: &WpColorManagementOutputV1,
        event: color_output::Event,
        id: &u32,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let color_output::Event::ImageDescriptionChanged = event
            && let Some(seen) = state.outputs.get_mut(id)
        {
            seen.ask(*id, queue);
        }
    }
}

impl Dispatch<WpImageDescriptionV1, (u32, u32)> for Session {
    fn event(
        state: &mut Self,
        description: &WpImageDescriptionV1,
        event: description::Event,
        question: &(u32, u32),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            description::Event::Ready { .. } => {
                description.get_information(queue, *question);
            }
            description::Event::Failed { cause, msg } => {
                tracing::info!(?cause, msg, "an output's color is not described");
                if let Some(seen) = state.asked(*question) {
                    seen.asked = false;
                }
            }
            _ => return,
        }
        // The information has an object of its own.
        description.destroy();
    }
}

impl Dispatch<WpImageDescriptionInfoV1, (u32, u32)> for Session {
    fn event(
        state: &mut Self,
        _: &WpImageDescriptionInfoV1,
        event: information::Event,
        question: &(u32, u32),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(seen) = state.asked(*question) else {
            return;
        };
        match event {
            information::Event::PrimariesNamed { primaries } => {
                seen.primaries = Some(primaries.into());
            }
            information::Event::TfNamed { tf } => seen.curve = Some(tf.into()),
            information::Event::Done => (seen.asked, seen.described) = (false, true),
            _ => {}
        }
    }
}
