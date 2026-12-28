//! The choice of a proxy by sources that count how often they are asked;
//! no socket is opened.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::{Choice, LIMIT, Sources};
use crate::client::Proxy;
use crate::system::Reader;

/// What the sources were asked: the environment how often, the system for which addresses.
#[derive(Clone, Default)]
struct Seen(Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>);

impl Seen {
    fn take(&self) -> (usize, Vec<String>) {
        let addresses = std::mem::take(&mut *self.1.lock().unwrap());
        (self.0.swap(0, Ordering::SeqCst), addresses)
    }

    /// The choice of a new client, its sources naming these proxies.
    fn choice(&self, environment: Option<&'static str>, system: &'static [&'static str]) -> Choice {
        let of_environment = Arc::clone(&self.0);
        let of_system = Arc::clone(&self.1);
        Choice::new(Sources {
            environment: Box::new(move || {
                of_environment.fetch_add(1, Ordering::SeqCst);
                Proxy::first(&[environment?.to_string()])
            }),
            system: Arc::new(move |address, _, tell| {
                of_system.lock().unwrap().push(address.to_string());
                tell(system.iter().map(|entry| entry.to_string()).collect());
            }),
            limit: LIMIT,
        })
    }
}

fn host(choice: &Choice, address: &str) -> Option<String> {
    choice.proxy(address).map(|proxy| proxy.host().to_string())
}



#[test]
fn the_choice_of_a_proxy() {
    const ENVIRONMENT: Option<&str> = Some("http://environment.test:1");
    const SYSTEM: &[&str] = &["http://system.test:1"];
    let seen = Seen::default();
    let choice = seen.choice(ENVIRONMENT, SYSTEM);
    for local in [
        "http://127.0.0.1:8080/a",
        "https://localhost",
        "https://LocalHost:1/a",
        "http://[::1]:8080/a",
    ] {
        assert_eq!(host(&choice, local), None, "{local}");
    }
    assert_eq!(seen.take(), (0, vec![]), "nothing is read for this machine");
    assert_eq!(
        host(&choice, "https://localhost.test/").as_deref(),
        Some("environment.test")
    );
    assert_eq!(seen.take(), (1, vec![]), "the system is not asked");

    let asked = |address: &str| (1, vec![address.to_string()]);
    let office = "https://office.test/";
    let choice = seen.choice(None, SYSTEM);
    let found = host(&choice, "https://Office.test/a?b=c");
    assert_eq!(found.as_deref(), Some("system.test"));
    assert_eq!(seen.take(), asked(office), "neither the path nor the query");
    let found = host(&choice, "https://office.test/d");
    assert_eq!(found.as_deref(), Some("system.test"));
    assert_eq!(seen.take(), (0, vec![]), "kept for the origin");
    host(&choice, "https://office.test:444/a");
    assert_eq!(seen.take(), asked("https://office.test:444/"));
    host(&seen.choice(None, SYSTEM), office);
    assert_eq!(seen.take(), asked(office), "another client reads anew");

    assert_eq!(host(&seen.choice(None, &[]), office), None);
}



#[test]
fn settings_that_come_late() {
    let limit = Duration::from_millis(300);
    let of = |system: Reader| {
        Choice::new(Sources {
            environment: Box::new(|| None),
            system,
            limit,
        })
    };
    let (goes_on, waits) = channel::<()>();
    let (told, tells) = channel();
    let waits = Mutex::new(waits);
    let choice = of(Arc::new(move |_, _, tell| {
        tell(vec!["http://manual.test:1".to_string()]);
        waits.lock().unwrap().recv().unwrap();
        tell(vec!["http://script.test:1".to_string()]);
        told.send(()).unwrap();
    }));
    let address = "https://office.test/";
    let start = Instant::now();
    assert_eq!(host(&choice, address).as_deref(), Some("manual.test"));
    assert!(start.elapsed() >= limit, "a better answer may come");
    goes_on.send(()).unwrap();
    tells.recv().unwrap();
    assert_eq!(host(&choice, address).as_deref(), Some("script.test"));

    let choice = of(Arc::new(|_, _, _| {
        loop {
            thread::park();
        }
    }));
    assert_eq!(host(&choice, address), None, "direct after the limit");
    let start = Instant::now();
    assert_eq!(host(&choice, address), None);
    assert!(start.elapsed() < limit, "the wait is once for an origin");
}
