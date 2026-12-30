use tokio::runtime::Handle;

pub async fn fetch() {
    let h = Handle::current();
    h.block_on(async {});
}
