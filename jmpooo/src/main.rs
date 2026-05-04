mod app;
mod components;

use app::App;
use tracing_subscriber::{filter::Targets, prelude::*};
use tracing_web::MakeWebConsoleWriter;

fn main() {
    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .without_time()
        .with_writer(MakeWebConsoleWriter::new())
        .with_filter(
            Targets::new()
                .with_target("jmpooo", tracing::Level::INFO)
                .with_default(tracing::Level::WARN),
        );

    tracing_subscriber::registry().with(fmt_layer).init();

    tracing::info!("Starting Yew application");
    yew::Renderer::<App>::new().render();
}
