use cove::{
    Result,
    application::board::{TicketStore, ingest},
    domain::ticket::{Event, EventKind, Execution, Harness},
    infrastructure::{
        cairn::CairnAdapter,
        claude, codex,
        paths::{data_dir, now},
        settings::Settings,
        sqlite::SqliteStore,
    },
    presentation::desktop,
};
use std::io::Read;

fn main() {
    if let Err(error) = run() {
        eprintln!("Cove: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "help" | "-h") => {
            println!(
                "Cove · a local board for agent conversations\n\n  cove                     Open the board\n  cove --demo              Preview the design with isolated example tickets\n  cove event               Ingest one normalized JSON event from stdin\n  cove codex-notify JSON   Receive a Codex agent-turn-complete notification\n  cove claude-hook         Receive Claude Code lifecycle JSON from stdin\n  cove connect-cairn ROOT  Connect to a local Cairn library (port 4317)\n  cove poll-cairn          Refresh Cairn once without opening the app\n  cove list               Print tracked tickets as JSON\n\nCOVE_DATA_DIR overrides the private local storage directory."
            );
            Ok(())
        }
        Some("codex-notify") => notify(&args[1..]),
        Some("claude-hook") if args.len() == 1 => claude_hook(),
        Some("event" | "connect-cairn" | "poll-cairn" | "list") => {
            let directory = data_dir()?;
            let mut store = SqliteStore::open(&directory.join("board.sqlite"))?;
            match args[0].as_str() {
                "event" => {
                    if args.len() != 1 {
                        return Err("cove event reads one JSON event from stdin".into());
                    }
                    let mut payload = String::new();
                    std::io::stdin().take(8193).read_to_string(&mut payload)?;
                    if payload.len() > 8192 {
                        return Err("Event exceeds 8 KB".into());
                    }
                    let event: Event = serde_json::from_str(&payload)?;
                    ingest(&mut store, &event, now())?;
                }
                "connect-cairn" => {
                    if args.len() != 2 {
                        return Err("Expected an absolute Cairn library path".into());
                    }
                    let mut settings = Settings::load(&directory)?;
                    settings.cairn_root = Some(args[1].clone().into());
                    settings.save(&directory)?;
                    println!(
                        "Cairn configured at 127.0.0.1:{} (read only)",
                        settings.cairn_port
                    );
                }
                "poll-cairn" => {
                    let count =
                        CairnAdapter::new()?.poll(&Settings::load(&directory)?, &mut store)?;
                    println!("Refreshed {count} Cairn conversations");
                }
                "list" => println!("{}", serde_json::to_string_pretty(&store.tickets()?)?),
                _ => unreachable!(),
            }
            Ok(())
        }
        None => desktop::run(false),
        Some("--demo") if args.len() == 1 => desktop::run(true),
        Some(_) => Err("Unknown command; use cove --help".into()),
    }
}

fn claude_hook() -> Result<()> {
    let mut payload = String::new();
    std::io::stdin()
        .take(256_001)
        .read_to_string(&mut payload)?;
    let Some(event) = claude::lifecycle(&payload, now())? else {
        return Ok(());
    };
    let directory = data_dir()?;
    let mut store = SqliteStore::open(&directory.join("board.sqlite"))?;
    ingest(&mut store, &event, now())?;
    if event.kind == EventKind::Disconnected {
        store.reconcile(
            Harness::ClaudeCode,
            &event.conversation_id,
            Execution::Unknown,
        )?;
    }
    Ok(())
}

fn notify(arguments: &[String]) -> Result<()> {
    let (payload, forward) = match arguments {
        [payload] => (payload, &[][..]),
        [flag, command @ .., payload] if flag == "--forward" && !command.is_empty() => (payload, command),
        _ => return Err("Expected a notification JSON argument, optionally preceded by --forward PROGRAM [ARGS...]".into()),
    };
    if payload.len() > 256_000 {
        return Err("Codex notification exceeds 256 KB".into());
    }
    let result = (|| -> Result<()> {
        let event = codex::completion(payload, now())?;
        let directory = data_dir()?;
        let mut store = SqliteStore::open(&directory.join("board.sqlite"))?;
        ingest(&mut store, &event, now())?;
        Ok(())
    })();
    let forwarded = codex::forward_notification(forward, payload);
    result?;
    forwarded
}
