//! Linux: PipeWire's object graph, read through a short connection on every call (nothing stays open).
//!
//! A program capturing from a microphone is a node of `media.class` `Stream/Input/Audio` that is running and has a
//! link whose output node is a source (`Audio/Source...`, including virtual sources such as echo cancelling, or
//! `Audio/Duplex`). A stream linked only to a sink (`Audio/Sink`, i.e. recording a sink's monitor) records what the
//! computer plays, not a microphone, and is left out. Streams from PulseAudio clients (browsers) go through
//! `pipewire-pulse` and look the same.
//!
//! - Registry, globals and their properties: <https://docs.pipewire.org/group__pw__registry.html>
//! - Property keys (`media.class`, `link.output.node`, `link.input.node`, `application.process.id`,
//!   `application.process.binary`, `application.name`): <https://docs.pipewire.org/group__pw__keys.html>
//! - Node info and state: <https://docs.pipewire.org/group__pw__node.html>
//! - Round trips with `pw_core_sync` and the `done` event: <https://docs.pipewire.org/page_tutorial3.html>
//!
//! The application keys are not in a node's registry properties, only in its full info, so each capture stream is
//! bound to read them. Streams from PulseAudio clients carry them on the node; native PipeWire clients (`pw-record`,
//! cpal) only on their client object, so clients are bound too and fill in what the node lacks.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;
use pw::client::{Client, ClientListener};
use pw::node::{Node, NodeListener, NodeState};
use pw::types::ObjectType;

use super::{MicUser, exe_name};

/// The longest a call waits for the PipeWire server.
const TIMEOUT: Duration = Duration::from_secs(2);

/// The application keys of a stream node or of a client.
#[derive(Default, Clone)]
struct App {
    pid: u32,
    binary: String,
    name: String,
}

impl App {
    fn read(&mut self, p: &pw::spa::utils::dict::DictRef) {
        if let Some(pid) = p.get("application.process.id").and_then(|v| v.parse().ok()) {
            self.pid = pid;
        }
        if let Some(v) = p.get("application.process.binary") {
            self.binary = v.to_string();
        }
        if let Some(v) = p.get("application.name") {
            self.name = v.to_string();
        }
    }
}

/// What a capture stream's full info says.
#[derive(Default)]
struct StreamInfo {
    running: bool,
    client: Option<u32>,
    app: App,
}

#[derive(Default)]
struct Graph {
    /// `media.class` of every node.
    classes: HashMap<u32, String>,
    /// Links as (output node, input node).
    links: Vec<(u32, u32)>,
    /// Bound capture streams and clients, kept alive until their info has arrived.
    nodes: Vec<(Node, NodeListener)>,
    clients: Vec<(Client, ClientListener)>,
}

pub fn mic_users() -> Result<Vec<MicUser>, String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| format!("PipeWire: {e}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| format!("PipeWire: {e}"))?;
    let core = context.connect_rc(None).map_err(|e| format!("PipeWire is not running: {e}"))?;
    let registry = core.get_registry_rc().map_err(|e| format!("PipeWire: {e}"))?;

    let graph = Rc::new(RefCell::new(Graph::default()));
    let infos: Rc<RefCell<HashMap<u32, StreamInfo>>> = Rc::default();
    let clients: Rc<RefCell<HashMap<u32, App>>> = Rc::default();
    let failed: Rc<RefCell<Option<String>>> = Rc::default();
    let waiting: Rc<Cell<Option<pw::spa::utils::result::AsyncSeq>>> = Rc::default();

    let _core_listener = core
        .add_listener_local()
        .done({
            let (waiting, ml) = (waiting.clone(), mainloop.clone());
            move |id, seq| {
                if id == pw::core::PW_ID_CORE && waiting.get() == Some(seq) {
                    waiting.set(None);
                    ml.quit();
                }
            }
        })
        .error({
            let (failed, ml) = (failed.clone(), mainloop.clone());
            move |id, _seq, res, message| {
                if id == pw::core::PW_ID_CORE {
                    *failed.borrow_mut() = Some(format!("PipeWire error {res}: {message}"));
                    ml.quit();
                }
            }
        })
        .register();

    let _registry_listener = registry
        .add_listener_local()
        .global({
            let (graph, infos, clients, registry) = (graph.clone(), infos.clone(), clients.clone(), registry.downgrade());
            move |global| {
                let props = global.props.as_ref();
                let prop = |k: &str| props.and_then(|p| p.get(k));
                match global.type_ {
                    ObjectType::Node => {
                        let class = prop("media.class").unwrap_or_default().to_string();
                        if class == "Stream/Input/Audio" {
                            let bound = registry.upgrade().and_then(|r| r.bind::<Node, _>(global).ok());
                            if let Some(node) = bound {
                                let id = global.id;
                                let infos = infos.clone();
                                let listener = node
                                    .add_listener_local()
                                    .info(move |info| {
                                        let mut infos = infos.borrow_mut();
                                        let s = infos.entry(id).or_default();
                                        s.running = matches!(info.state(), NodeState::Running);
                                        if let Some(p) = info.props() {
                                            if let Some(c) = p.get("client.id").and_then(|v| v.parse().ok()) {
                                                s.client = Some(c);
                                            }
                                            s.app.read(p);
                                        }
                                    })
                                    .register();
                                graph.borrow_mut().nodes.push((node, listener));
                            }
                        }
                        graph.borrow_mut().classes.insert(global.id, class);
                    }
                    ObjectType::Client => {
                        if let Some(client) = registry.upgrade().and_then(|r| r.bind::<Client, _>(global).ok()) {
                            let (id, clients) = (global.id, clients.clone());
                            let listener = client
                                .add_listener_local()
                                .info(move |info| {
                                    if let Some(p) = info.props() {
                                        clients.borrow_mut().entry(id).or_default().read(p);
                                    }
                                })
                                .register();
                            graph.borrow_mut().clients.push((client, listener));
                        }
                    }
                    ObjectType::Link => {
                        let out = prop("link.output.node").and_then(|v| v.parse().ok());
                        let inp = prop("link.input.node").and_then(|v| v.parse().ok());
                        if let (Some(o), Some(i)) = (out, inp) {
                            graph.borrow_mut().links.push((o, i));
                        }
                    }
                    _ => {}
                }
            }
        })
        .register();

    let timed_out = Rc::new(Cell::new(false));
    let timer = mainloop.loop_().add_timer({
        let (timed_out, ml) = (timed_out.clone(), mainloop.clone());
        move |_| {
            timed_out.set(true);
            ml.quit();
        }
    });
    timer.update_timer(Some(TIMEOUT), None).into_result().map_err(|e| format!("PipeWire timer: {e}"))?;

    // Two round trips: the first brings every global (and sends the binds), the second the bound nodes' info.
    for _ in 0..2 {
        waiting.set(Some(core.sync(0).map_err(|e| format!("PipeWire: {e}"))?));
        while waiting.get().is_some() && !timed_out.get() && failed.borrow().is_none() {
            mainloop.run();
        }
        if let Some(e) = failed.borrow_mut().take() {
            return Err(e);
        }
        if timed_out.get() {
            return Err("PipeWire did not answer".into());
        }
    }

    let graph = graph.borrow();
    let infos = infos.borrow();
    let clients = clients.borrow();
    let from_source = |node: u32| {
        graph.links.iter().any(|&(o, i)| {
            i == node && graph.classes.get(&o).is_some_and(|c| c.starts_with("Audio/Source") || c.starts_with("Audio/Duplex"))
        })
    };
    let mut ids: Vec<u32> = infos.keys().copied().collect();
    ids.sort_unstable();
    Ok(ids
        .into_iter()
        .filter(|id| infos[id].running && from_source(*id))
        .map(|id| {
            let s = &infos[&id];
            let mut app = s.app.clone();
            // A native client's node has only a name; the process is on its client.
            if app.pid == 0 && let Some(c) = s.client.and_then(|c| clients.get(&c)) {
                app.pid = c.pid;
                app.binary = c.binary.clone();
                if app.name.is_empty() {
                    app.name = c.name.clone();
                }
            }
            MicUser { pid: app.pid, exe: exe_name(&app.binary), name: app.name }
        })
        .collect())
}
