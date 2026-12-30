use tokio::runtime::Runtime;

pub fn start() {
    let rt = Runtime::new().unwrap();
    rt.block_on(async {});
}
