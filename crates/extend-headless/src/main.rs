// Modified for standalone MCP packaging; original MIT attribution: LICENSES/ORIGIN-MIT.txt.
use feature_runtime::{
    catalog::{Catalog, Selection},
    default_root, Error, Runtime,
};
use rmcp::ServiceExt;
use serde_json::json;
use std::io::Read;
#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Runtime::new(default_root()?);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("--help");
    let value = match (command, args.len()) {
        ("--help", 1) | ("help", 1) | ("--help", 0) => {
            println!("extend-headless catalog|selection|plan|readiness|preset full|creator|stream desktop|no-ui|save|mcp|reconcile-unknown PROFILE JOB ACKNOWLEDGEMENT\nSave reads a complete versioned selection JSON from stdin with its current revision. MCP cannot change local selection. No services are installed or started automatically.");
            return Ok(());
        }
        ("mcp", 1) => {
            let server = extend_headless::ExtendServer::new(runtime)
                .serve(rmcp::transport::stdio())
                .await?;
            server.waiting().await?;
            return Ok(());
        }
        ("catalog", 1) => json!(Catalog::bundled()),
        ("selection", 1) => json!(runtime.selection()?),
        ("plan", 1) => json!(runtime.observed_plan(&runtime.selection()?).await?),
        ("readiness", 1) => runtime.readiness().await?,
        ("preset", 3) if matches!(args[2].as_str(), "desktop" | "no-ui") => {
            let mut s = Catalog::bundled().preset(&args[1], args[2] == "desktop")?;
            s.revision = runtime.selection()?.revision;
            json!(s)
        }
        ("reconcile-unknown", 4) => json!(runtime.reconcile_unknown(&args[1], &args[2], &args[3])?),
        ("save", 1) => {
            let mut input = String::new();
            std::io::stdin().take(65537).read_to_string(&mut input)?;
            if input.len() > 65536 {
                return Err(Error::invalid().into());
            }
            let s: Selection = serde_json::from_str(&input)?;
            let revision = s.revision;
            json!(runtime.save(s, revision)?)
        }
        _ => return Err(Error::invalid().into()),
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}
