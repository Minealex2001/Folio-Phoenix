//! The transcription queue: one thread owns the model ([`Transcriber`], Whisper in the worker binary)
//! and serves final utterances in order (never dropped) and, when idle, the latest partial (replaced by a
//! newer one, aborted when a final arrives).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use web_time::Instant;

use crate::proto::Lane;

/// Speech to text. `abort` is polled during the work; returning early is allowed when it says so.
pub trait Transcriber: Send {
    fn run(&mut self, audio: &[f32], partial: bool, language: Option<&str>, prompt: Option<&str>, abort: Abort) -> Result<String, String>;
}

/// Polled during the work: `true` = stop now (a final utterance is waiting).
pub type Abort = Arc<dyn Fn() -> bool + Send + Sync>;

/// What the loaded model is.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub backend: String,
    pub device: Option<String>,
    pub model: String,
    pub load_ms: u64,
    /// GPU wanted but the processor is used.
    pub gpu_fallback: Option<String>,
}

/// Loads the model on the queue's thread (GPU contexts belong to the thread that made them).
pub type Loader = Box<dyn FnOnce() -> Result<(Box<dyn Transcriber>, Ready), String> + Send>;

#[derive(Clone, Debug)]
pub struct Request {
    pub lane: Lane,
    pub start_ms: i64,
    pub end_ms: i64,
    pub audio: Vec<f32>,
    pub partial: bool,
    pub prompt: Option<String>,
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub lane: Lane,
    pub start_ms: i64,
    pub end_ms: i64,
    pub partial: bool,
    pub text: String,
    pub error: Option<String>,
    pub aborted: bool,
    pub infer_ms: u64,
}

pub enum Out {
    Ready(Result<Ready, String>),
    Done(Reply),
}

#[derive(Default)]
struct Q {
    finals: VecDeque<Request>,
    partial: Option<Request>,
    running_final: bool,
    running_partial: bool,
    shutdown: bool,
    /// Loading failed: requests are answered with an error at once.
    broken: Option<String>,
}

struct Shared {
    q: Mutex<Q>,
    cv: Condvar,
    abort: AtomicBool,
}

pub struct Queue {
    sh: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Queue {
    pub fn start(loader: Loader, out: Sender<Out>) -> Self {
        Self::open(loader, out, false)
    }

    /// The model is not loaded until there is something for it.
    pub fn lazy(loader: Loader, out: Sender<Out>) -> Self {
        Self::open(loader, out, true)
    }

    fn open(loader: Loader, out: Sender<Out>, lazy: bool) -> Self {
        let sh = Arc::new(Shared { q: Mutex::new(Q::default()), cv: Condvar::new(), abort: AtomicBool::new(false) });
        let s2 = sh.clone();
        let thread = std::thread::Builder::new()
            .name("folio-transcribe".into())
            .spawn(move || {
                if lazy {
                    let mut q = s2.q.lock().unwrap();
                    while q.finals.is_empty() && q.partial.is_none() {
                        if q.shutdown {
                            return;
                        }
                        q = s2.cv.wait(q).unwrap();
                    }
                }
                let mut model = match loader() {
                    Ok((m, r)) => {
                        let _ = out.send(Out::Ready(Ok(r)));
                        Some(m)
                    }
                    Err(e) => {
                        s2.q.lock().unwrap().broken = Some(e.clone());
                        let _ = out.send(Out::Ready(Err(e)));
                        None
                    }
                };
                loop {
                    let req = {
                        let mut q = s2.q.lock().unwrap();
                        loop {
                            if let Some(r) = q.finals.pop_front() {
                                q.running_final = true;
                                break Some(r);
                            }
                            if q.shutdown {
                                break None;
                            }
                            if let Some(r) = q.partial.take() {
                                q.running_partial = true;
                                s2.abort.store(false, Ordering::SeqCst);
                                break Some(r);
                            }
                            q = s2.cv.wait(q).unwrap();
                        }
                    };
                    let Some(req) = req else { break };
                    let t0 = Instant::now();
                    let res = match model.as_mut() {
                        Some(m) => {
                            let ab = s2.clone();
                            let partial = req.partial;
                            m.run(&req.audio, req.partial, req.language.as_deref(), req.prompt.as_deref(), Arc::new(move || partial && ab.abort.load(Ordering::Relaxed)))
                        }
                        None => Err(s2.q.lock().unwrap().broken.clone().unwrap_or_default()),
                    };
                    let aborted = req.partial && s2.abort.load(Ordering::Relaxed);
                    let (text, error) = match res {
                        Ok(t) => (t, None),
                        Err(e) => (String::new(), Some(e)),
                    };
                    let reply = Reply { lane: req.lane, start_ms: req.start_ms, end_ms: req.end_ms, partial: req.partial, text, error, aborted, infer_ms: t0.elapsed().as_millis() as u64 };
                    {
                        let mut q = s2.q.lock().unwrap();
                        q.running_final = false;
                        q.running_partial = false;
                    }
                    if out.send(Out::Done(reply)).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn transcription thread");
        Self { sh, thread: Some(thread) }
    }

    pub fn submit(&self, r: Request) {
        let mut q = self.sh.q.lock().unwrap();
        if r.partial {
            q.partial = Some(r);
        } else {
            q.finals.push_back(r);
            q.partial = None;
            if q.running_partial {
                self.sh.abort.store(true, Ordering::SeqCst);
            }
        }
        self.sh.cv.notify_one();
    }

    /// Finals waiting or running.
    pub fn pending_finals(&self) -> usize {
        let q = self.sh.q.lock().unwrap();
        q.finals.len() + q.running_final as usize
    }

    /// Nothing queued or running: a partial may be asked for.
    pub fn idle(&self) -> bool {
        let q = self.sh.q.lock().unwrap();
        q.finals.is_empty() && q.partial.is_none() && !q.running_final && !q.running_partial
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        {
            let mut q = self.sh.q.lock().unwrap();
            q.shutdown = true;
            q.partial = None;
        }
        self.sh.abort.store(true, Ordering::SeqCst);
        self.sh.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Lines Whisper makes up on silence or noise (seen with Spanish models): dropped.
pub fn is_hallucination(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return true;
    }
    let letters = t.chars().filter(|c| c.is_alphanumeric()).count();
    if letters == 0 {
        return true;
    }
    const KNOWN: [&str; 8] = ["amara.org", "subtítulos realizados", "subtitulos realizados", "gracias por ver", "suscríbete", "thanks for watching", "[música]", "(música)"];
    KNOWN.iter().any(|k| t.contains(k))
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// A transcriber for tests: says how long the audio was and which way its level went.
    pub struct Echo {
        pub delay_ms: u64,
    }

    impl Transcriber for Echo {
        fn run(&mut self, audio: &[f32], partial: bool, _: Option<&str>, _: Option<&str>, abort: Abort) -> Result<String, String> {
            let end = Instant::now() + web_time::Duration::from_millis(self.delay_ms);
            while Instant::now() < end {
                if abort() {
                    return Err("aborted".into());
                }
                std::thread::sleep(web_time::Duration::from_millis(2));
            }
            Ok(format!("{}{} ms", if partial { "… " } else { "" }, audio.len() / 16))
        }
    }

    /// The light model of the tests: it marks what it writes, and does not know Basque.
    struct Picky;

    impl Transcriber for Picky {
        fn run(&mut self, audio: &[f32], _: bool, lang: Option<&str>, _: Option<&str>, _: Abort) -> Result<String, String> {
            if lang == Some("eu") { Err("language eu".into()) } else { Ok(format!("~{}", audio.len() / 16)) }
        }
    }

    pub fn picky_loader() -> Loader {
        Box::new(|| Ok((Box::new(Picky) as Box<dyn Transcriber>, Ready { backend: "test".into(), device: None, model: "picky".into(), load_ms: 0, gpu_fallback: None })))
    }

    pub fn echo_loader(delay_ms: u64) -> Loader {
        Box::new(move || Ok((Box::new(Echo { delay_ms }) as Box<dyn Transcriber>, Ready { backend: "test".into(), device: None, model: "echo".into(), load_ms: 0, gpu_fallback: None })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use web_time::Duration;

    fn req(start: i64, partial: bool) -> Request {
        Request { lane: Lane::Mic, start_ms: start, end_ms: start + 1000, audio: vec![0.0; 16_000], partial, prompt: None, language: None }
    }

    #[test]
    fn finals_come_back_in_order_and_a_final_aborts_the_running_partial() {
        let (tx, rx) = channel();
        let q = Queue::start(testing::echo_loader(60), tx);
        assert!(matches!(rx.recv().unwrap(), Out::Ready(Ok(_))));
        q.submit(req(0, true));
        std::thread::sleep(Duration::from_millis(15));
        q.submit(req(1, false));
        q.submit(req(2, false));
        let mut got = Vec::new();
        while got.iter().filter(|r: &&Reply| !r.partial).count() < 2 {
            if let Out::Done(r) = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                got.push(r);
            }
        }
        assert!(got[0].partial && got[0].aborted, "{got:?}");
        assert_eq!(got.iter().filter(|r| !r.partial).map(|r| r.start_ms).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(got[1].text, "1000 ms");
        assert_eq!(q.pending_finals(), 0);
        assert!(q.idle());
    }

    #[test]
    fn a_model_that_fails_to_load_answers_every_request_with_the_error() {
        let (tx, rx) = channel();
        let q = Queue::start(Box::new(|| Err("no model".into())), tx);
        assert!(matches!(rx.recv().unwrap(), Out::Ready(Err(e)) if e == "no model"));
        q.submit(req(0, false));
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Out::Done(r) => assert_eq!(r.error.as_deref(), Some("no model")),
            _ => panic!(),
        }
    }

    #[test]
    fn hallucinations_are_recognised() {
        assert!(is_hallucination("Subtítulos realizados por la comunidad de Amara.org"));
        assert!(is_hallucination(" ... "));
        assert!(!is_hallucination("Vale, empezamos."));
    }
}
