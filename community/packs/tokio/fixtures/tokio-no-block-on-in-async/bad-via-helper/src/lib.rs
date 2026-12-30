use tokio::runtime::Handle;

fn run_sync() {
    Handle::current().block_on(async {});
}

pub async fn fetch() {
    run_sync();
}
