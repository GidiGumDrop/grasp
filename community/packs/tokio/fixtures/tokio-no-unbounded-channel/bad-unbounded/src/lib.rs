use tokio::sync::mpsc;

pub fn make_queue() {
    let (_tx, _rx) = mpsc::unbounded_channel::<String>();
}
