use clap::Parser;

#[tokio::main]
async fn main() {
    // Reset SIGPIPE to default so piping output (e.g. `braint ls | head`) doesn't panic.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let cli = braint_cli::args::Cli::parse();
    if let Err(e) = braint_cli::commands::dispatch(&cli).await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
