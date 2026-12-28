//! What is asked of the phone aloud and what is answered to it (`folio_quill::orders`).

pub use folio_quill::orders::{MediaKey, Order, PowerAct, Reply};
pub use folio_quill::reach::Via;

#[uniffi::remote(Enum)]
pub enum Order {
    Torch { on: bool },
    Silent { on: bool },
    Vibrate,
    Volume { steps: i32 },
    Media { what: MediaKey },
    Listen { what: String },
    Timer { seconds: u32 },
    Alarm { hour: u32, minute: u32 },
    Call { who: String },
    Write { who: String, text: String, via: Option<Via> },
    Open { name: String },
    Go { place: String },
    Wifi,
    Bluetooth,
    Web { text: String },
    Task { line: String },
    Event { line: String },
    Power { what: PowerAct },
    Copied { ask: String },
    Rest { text: String },
    Ask,
}

#[uniffi::remote(Enum)]
pub enum MediaKey {
    Play,
    Pause,
    Next,
    Previous,
}

#[uniffi::remote(Enum)]
pub enum PowerAct {
    Off,
    Restart,
    Sleep,
    Lock,
}

#[uniffi::remote(Enum)]
pub enum Reply {
    Yes,
    No,
    Text { text: String },
    By { via: Via },
    Other,
}

#[uniffi::remote(Enum)]
pub enum Via {
    WhatsApp,
    Sms,
    Telegram,
    Share,
}

/// Those of a computer are a question here.
fn here(o: Order) -> Order {
    match o {
        Order::Power { .. } | Order::Copied { .. } => Order::Ask,
        o => o,
    }
}

/// What is asked for.
#[uniffi::export]
pub fn order(said: String) -> Order {
    here(folio_quill::orders::order(&said))
}

/// The same when more than one thing may be asked for. Never empty; with [`Order::Ask`], it is the only one.
#[uniffi::export]
pub fn orders(said: String) -> Vec<Order> {
    let all: Vec<Order> = folio_quill::orders::orders(&said).into_iter().map(here).collect();
    if all.len() > 1 && all.contains(&Order::Ask) { vec![Order::Ask] } else { all }
}

/// What is answered to a message that waits to be sent. A doubt is never [`Reply::Yes`].
#[uniffi::export]
pub fn reply(said: String) -> Reply {
    folio_quill::orders::reply(&said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_of_a_computer_is_a_question() {
        assert_eq!(order("Apaga el ordenador".into()), Order::Ask);
        assert_eq!(orders("Enciende la linterna y apaga el ordenador".into()), vec![Order::Ask]);
        assert_eq!(orders("Enciende la linterna y sube el volumen".into()).len(), 2);
        // What is not understood after an order is not lost: it is asked on its own.
        assert_eq!(orders("Enciende la linterna y dime qué tengo mañana".into()), vec![Order::Torch { on: true }, Order::Rest { text: "Dime qué tengo mañana".into() }]);
    }
}
