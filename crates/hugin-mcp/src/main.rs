//! `hugin-mcp`: speaks the Model Context Protocol on standard input and
//! output. Nothing but protocol messages may be written to standard output.

use clap::Parser;
use hugin_mcp::context::Context;
use hugin_mcp::registry::Registry;
use hugin_mcp::rpc;
use hugin_mcp::toolbox::Toolbox;
use hugin_proto::Endpoint;
use std::sync::Arc;

/// An engine named on the command line: `NAME=ENDPOINT`.
fn named_engine(text: &str) -> Result<(String, Endpoint), String> {
    let (name, endpoint) = text
        .split_once('=')
        .ok_or_else(|| format!("'{text}' must be NAME=ENDPOINT"))?;
    if name.is_empty() {
        return Err(format!("'{text}' has no name before the ="));
    }
    Ok((name.to_string(), endpoint.parse()?))
}

#[derive(Debug, Parser)]
#[command(
    version,
    about = "MCP server for measuring and controlling hugind engines"
)]
struct Args {
    /// An engine to know by name: NAME=unix:PATH or NAME=quic:HOST:PORT.
    /// May be given several times. The engine on this machine's per-user
    /// socket is always known, as "local".
    #[arg(long, value_name = "NAME=ENDPOINT", value_parser = named_engine)]
    engine: Vec<(String, Endpoint)>,

    /// Do not look for engines announced on the local network by mDNS.
    #[arg(long)]
    no_discovery: bool,

    /// Trust engines on other machines that have not been met before.
    /// Without this one must first be met by the user, for example with
    /// `hugin-ctl -c ENGINE --accept-new hello`.
    #[arg(long)]
    accept_new: bool,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args = Args::parse();
    let mut registry = Registry::new(args.engine);
    if args.accept_new {
        registry.set_net(hugin_client::NetConfig {
            accept_new: true,
            ..hugin_client::NetConfig::for_user()
        });
    }
    let registry = Arc::new(registry);
    // Kept until the server ends. Without it the engines that are named
    // or local can still be reached.
    let _discovery = if args.no_discovery {
        None
    } else {
        hugin_mcp::discovery::start(Arc::clone(&registry))
            .inspect_err(|reason| eprintln!("hugin-mcp: no mDNS discovery: {reason}"))
            .ok()
    };
    let context = Context::new(registry);
    let toolbox = Arc::new(Toolbox::new(context));
    let input = tokio::io::BufReader::new(tokio::io::stdin());
    rpc::serve(input, tokio::io::stdout(), toolbox).await
}
