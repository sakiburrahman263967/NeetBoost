use netboost_app::MainWindow;
use slint::ComponentHandle;

fn main() {
    let ui = MainWindow::new().expect("window");
    netboost_app::bind_all(&ui);
    // NETBOOST_DB overrides the location (Android will pass its app-data dir here).
    let db = std::env::var("NETBOOST_DB").unwrap_or_else(|_| "netboost.db".into());
    netboost_app::open_db(&ui, &db);
    ui.run().expect("run");
}
