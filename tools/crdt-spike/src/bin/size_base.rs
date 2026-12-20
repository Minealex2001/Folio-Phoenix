//! Binario de referencia: misma forma, sin ningún CRDT.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let v: Vec<String> = args.iter().map(|a| a.to_uppercase()).collect();
    println!("{} {:?}", v.len(), v);
}
