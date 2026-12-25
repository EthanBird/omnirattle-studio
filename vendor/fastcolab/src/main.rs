mod kernel;
mod local;
mod remote;

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use local::Store;
use serde_json::Value;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

static HELP: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../assets/help.json")).unwrap());
const SHELL_HELP: &str = "Usage: fastcolab [--config PATH] shell [-s NAME] [--prompt]

Enter one CLI command per line. Use 'use NAME' to select a session, 'use -'
to clear it, 'py <source>' to execute one line of Python, and 'exit' to quit.
Use shell quoting for arguments, for example exec -f 'D:\\my work\\test.py'.
--prompt also prints the prompt when stdin is redirected. No background daemon.";

#[derive(Parser)]
#[command(
    name = "fastcolab",
    disable_help_flag = true,
    disable_help_subcommand = true
)]
struct Cli {
    #[arg(long)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Shell {
        #[arg(short, long)]
        session: Option<String>,
        #[arg(long)]
        prompt: bool,
    },
    Log {
        #[arg(short, long)]
        session: Option<String>,
        #[arg(short = 'n', long)]
        lines: Option<usize>,
        #[arg(short = 't', long = "type")]
        kind: Option<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    Url {
        #[arg(short, long)]
        session: Option<String>,
        #[arg(long, default_value = "https://colab.research.google.com")]
        host: String,
    },
    Sessions {
        #[arg(long)]
        local: bool,
    },
    Status {
        #[arg(short, long)]
        session: Option<String>,
        #[arg(long)]
        local: bool,
    },
    Ls {
        #[arg(short, long)]
        session: Option<String>,
        #[arg(default_value = "content")]
        path: String,
    },
    Upload {
        #[arg(short, long)]
        session: Option<String>,
        local_path: PathBuf,
        remote_path: String,
    },
    Download {
        #[arg(short, long)]
        session: Option<String>,
        remote_path: String,
        local_path: PathBuf,
    },
    Rm {
        #[arg(short, long)]
        session: Option<String>,
        path: String,
    },
    Exec(kernel::Options),
}

fn help(topic: &str) -> i32 {
    if topic == "shell" {
        println!("{SHELL_HELP}");
        return 0;
    }
    let Some(page) = HELP[topic].as_str() else {
        eprintln!("No such command '{topic}'.");
        return 2;
    };
    println!("{page}");
    match topic {
        "" => println!(
            "  shell           Run consecutive commands, optionally bound to -s NAME\n\nfastcolab {} • compatible with google-colab-cli 0.8.1\n  sessions --local / status --local   Read local state without contacting Google\n  exec -s NAME --code 'print(42)'    Execute inline Python\n  --upstream COMMAND ...             Force the original colab executable",
            env!("CARGO_PKG_VERSION")
        ),
        "sessions" | "status" => {
            println!("  --local    Read the local snapshot only. The server state may differ.")
        }
        "exec" => {
            println!("  --code TEXT    Execute inline Python instead of reading stdin or a file.")
        }
        _ => (),
    }
    0
}

fn upstream(args: &[String], input: Option<&str>) -> Result<i32> {
    let exe = std::env::var_os("FASTCOLAB_UPSTREAM").unwrap_or_else(|| "colab".into());
    let mut cmd = Command::new(&exe);
    cmd.args(args);
    if input.is_some() {
        cmd.stdin(Stdio::piped()).env("PYTHONUTF8", "1");
    }
    let mut child = cmd.spawn().context(
        "Cannot start official colab. Install google-colab-cli or set FASTCOLAB_UPSTREAM.",
    )?;
    let sent = if let Some(code) = input {
        child.stdin.take().unwrap().write_all(code.as_bytes())
    } else {
        Ok(())
    };
    let status = child.wait()?;
    if status.success() {
        sent?;
    }
    Ok(status.code().unwrap_or(1))
}

// --code is a fastcolab extension. For OAuth refresh or unsupported runtimes
// translate it to the official stdin interface before invoking Python.
fn upstream_exec(args: &[String], code: Option<&str>) -> Result<i32> {
    let Some(code) = code else {
        return upstream(args, None);
    };
    let mut out = args.to_vec();
    let pos = out
        .iter()
        .position(|a| a == "--code" || a.starts_with("--code="))
        .context("Missing --code")?;
    if out.remove(pos) == "--code" {
        out.remove(pos);
    }
    upstream(&out, Some(code))
}

fn dispatch(args: &[String], mut shell_link: Option<&mut Option<kernel::Link>>) -> Result<i32> {
    let Some(first) = args.first() else {
        help("");
        return Ok(2);
    };
    if first == "--upstream" {
        return upstream(&args[1..], None);
    }
    if first == "--version" && args.len() == 1 {
        println!(
            "fastcolab {} (google-colab-cli 0.8.1)",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(0);
    }
    let mut start = 0;
    while start < args.len() {
        if args[start] == "--config" {
            start += 2;
        } else if args[start].starts_with("--config=") {
            start += 1;
        } else {
            break;
        }
    }
    let Some(rest) = args.get(start..) else {
        return upstream(args, None);
    };
    let help_flag = |v: &str| matches!(v, "--help" | "-h");
    match rest {
        [v] if help_flag(v) || v == "help" => return Ok(help("")),
        [v, flag] if help_flag(flag) && !v.starts_with('-') => return Ok(help(v)),
        [v, name] if v == "help" => return Ok(help(name)),
        [v] if v == "version" => {
            println!("Version: 0.8.1");
            return Ok(0);
        }
        [v] if matches!(v.as_str(), "readme" | "README") => {
            println!("{}", include_str!("../assets/README.md.txt"));
            return Ok(0);
        }
        [v] if matches!(v.as_str(), "skill" | "SKILL") => {
            println!("{}", include_str!("../assets/SKILL.md.txt"));
            return Ok(0);
        }
        _ => {}
    }
    let native = rest.first().map(String::as_str).unwrap_or("");
    if native != "exec"
        && let Some(link) = shell_link.as_mut()
    {
        link.take();
    }
    if !matches!(
        native,
        "shell"
            | "log"
            | "url"
            | "status"
            | "sessions"
            | "ls"
            | "rm"
            | "upload"
            | "download"
            | "exec"
    ) {
        return upstream(args, None);
    }
    if rest.iter().skip(1).any(|v| help_flag(v)) && !rest.iter().any(|a| a == "--") {
        return Ok(help(native));
    }
    if native == "url" && rest.iter().any(|a| a == "--open") {
        return upstream(args, None);
    }
    let cli = match Cli::try_parse_from(
        std::iter::once("fastcolab").chain(args.iter().map(String::as_str)),
    ) {
        Ok(c) => c,
        Err(e) => {
            e.print()?;
            return Ok(2);
        }
    };
    let store = Store::new(cli.config)?;
    use Action::*;
    match cli.action {
        Shell { session, prompt } => {
            ensure!(shell_link.is_none(), "Already in fastcolab shell");
            return shell(&args[..start], session, prompt);
        }
        Log {
            session,
            lines,
            kind,
            output,
        } => {
            if output
                .as_ref()
                .is_some_and(|p| p.extension().is_none_or(|e| e != "jsonl"))
            {
                return upstream(args, None);
            }
            store.log(
                session.as_deref(),
                lines,
                kind.as_deref(),
                output.as_deref(),
            )?;
        }
        Url {
            session: Some(name),
            host,
        } => store.url(&name, &host)?,
        Status {
            session,
            local: true,
        } => store.show(true, session.as_deref())?,
        Sessions { local: true } => store.show(false, None)?,
        Url { .. } | Status { .. } | Sessions { .. } => return upstream(args, None),
        action => {
            let (name, code) = match &action {
                Ls { session, .. }
                | Rm { session, .. }
                | Download { session, .. }
                | Upload { session, .. } => (session, None),
                Exec(o) => {
                    if shell_link.is_some() && o.file.is_none() && o.code.is_none() {
                        bail!("In shell use py SOURCE, exec --code TEXT or exec -f PATH");
                    }
                    if o.file
                        .as_ref()
                        .is_some_and(|p| p.extension().is_some_and(|e| e == "ipynb"))
                    {
                        return upstream(args, None);
                    }
                    (&o.session, o.code.as_deref())
                }
                _ => unreachable!(),
            };
            let mut link = shell_link.as_mut().and_then(|slot| slot.take());
            let data = store.read()?;
            // A unique, unexpired runtime can be addressed directly. Never
            // choose between multiple sessions or infer one from stale data.
            let names = data.as_object().unwrap();
            let automatic = name.is_none();
            let name = match name {
                Some(n) => n,
                None if names.len() == 1 => names.keys().next().unwrap(),
                None => return upstream_exec(args, code),
            };
            local::valid_name(name)?;
            let Some(state) = data.get(name) else {
                println!("[colab] Session '{name}' not found.");
                return Ok(1);
            };
            let Some(session) = remote::Session::new(&store, name, state) else {
                return upstream_exec(args, code);
            };
            if automatic {
                println!("[colab] Using unique session '{name}'.");
            }
            match &action {
                Exec(opts) => {
                    let rc = kernel::run(&session, opts, &mut link)?;
                    if let Some(slot) = shell_link {
                        *slot = link;
                    }
                    return Ok(rc);
                }
                Ls { path, .. } => session.list(path)?,
                Rm { path, .. } => session.remove(path)?,
                Download {
                    remote_path,
                    local_path,
                    ..
                } => session.download(remote_path, local_path)?,
                Upload {
                    remote_path,
                    local_path,
                    ..
                } => session.upload(local_path, remote_path)?,
                _ => unreachable!(),
            }
        }
    }
    Ok(0)
}

fn shell(prefix: &[String], mut session: Option<String>, force_prompt: bool) -> Result<i32> {
    let tty = io::stdin().is_terminal();
    if tty {
        println!("fastcolab shell • help | use NAME | py SOURCE | exit");
    }
    let mut last = 0;
    let mut link = None;
    loop {
        if tty || force_prompt {
            print!("fastcolab> ");
            io::stdout().flush()?;
        }
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if matches!(line, "exit" | "quit") {
            break;
        }
        let mut parts = if let Some(code) = line.strip_prefix("py ") {
            vec!["exec".into(), "--code".into(), code.into()]
        } else {
            match shell_words::split(line) {
                Ok(v) => v,
                Err(_) => {
                    eprintln!("Unclosed quote");
                    last = 2;
                    continue;
                }
            }
        };
        let Some(cmd) = parts.first() else { continue };
        if cmd == "use" {
            if parts.len() != 2 {
                eprintln!("Usage: use NAME (or use -)");
                last = 2;
                continue;
            }
            session = (parts[1] != "-").then(|| parts[1].clone());
            if tty {
                println!("Session: {}", session.as_deref().unwrap_or("(automatic)"));
            }
            last = 0;
            continue;
        }
        if let Some(name) = &session
            && matches!(
                cmd.as_str(),
                "ls" | "rm"
                    | "upload"
                    | "download"
                    | "exec"
                    | "status"
                    | "url"
                    | "log"
                    | "repl"
                    | "restart-kernel"
                    | "install"
                    | "drivemount"
                    | "edit"
                    | "ssh"
                    | "stop"
            )
            && !(cmd == "stop" && parts.iter().any(|arg| arg == "--all"))
            && !parts
                .iter()
                .skip(1)
                .any(|v| v.starts_with("-s") || v == "--session" || v.starts_with("--session="))
        {
            parts.splice(1..1, ["-s".into(), name.clone()]);
        }
        let mut args = prefix.to_vec();
        args.extend(parts);
        last = execute(&args, Some(&mut link));
        io::stdout().flush()?;
    }
    Ok(last)
}

fn execute(args: &[String], shell_link: Option<&mut Option<kernel::Link>>) -> i32 {
    match dispatch(args, shell_link) {
        Ok(rc) => rc,
        Err(err) => {
            eprintln!("[fastcolab] {err:#}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(execute(&args, None));
}
