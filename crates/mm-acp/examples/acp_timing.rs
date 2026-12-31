//! Times the phases of an ask against a real agent: start, session/new, first text, end.
//! `cargo run -p mm-acp --example acp_timing -- <program> [args...]`
use mm_acp::*;
use std::time::{Duration, Instant};

async fn turn(
    conn: &AcpConnection,
    events: &mut Events,
    s: &SessionId,
    p: &str,
) -> (Option<Duration>, Duration, usize) {
    let t0 = Instant::now();
    let fut = conn.prompt(s.clone(), vec![p.into()]);
    tokio::pin!(fut);
    let mut first = None;
    let mut chunks = 0;
    loop {
        tokio::select! {
            r = &mut fut => { r.expect("prompt"); break; }
            Some(ev) = events.recv() => match ev {
                Event::Update { update: Update::AgentText(_), .. } => { chunks += 1; first.get_or_insert(t0.elapsed()); }
                Event::Permission(r) => r.deny(),
                Event::AgentLog(l) => eprintln!("  log: {l}"),
                _ => {}
            },
        }
    }
    (first, t0.elapsed(), chunks)
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut a = std::env::args().skip(1);
    let cmd = AgentCommand::new(a.next().unwrap()).args(a);
    let dir = tempfile::tempdir().unwrap();
    let mcp: Vec<McpServerSpec> = match std::env::var("MCP_CMD") {
        Ok(c) => {
            let mut p = c.split_whitespace();
            vec![McpServerSpec::Stdio {
                name: "mm".into(),
                command: p.next().unwrap().into(),
                args: p.map(Into::into).collect(),
                env: Default::default(),
            }]
        }
        Err(_) => vec![],
    };
    let t = Instant::now();
    let (conn, mut events) = connect(&cmd, ClientOptions::new(dir.path()))
        .await
        .expect("connect");
    println!("connect+initialize: {:?}", t.elapsed());
    for i in 0..2 {
        let t = Instant::now();
        let s = conn
            .new_session(NewSession {
                mcp_servers: mcp.clone(),
                ..Default::default()
            })
            .await
            .expect("new");
        println!("session/new #{i}: {:?}", t.elapsed());
        let (f, e, c) = turn(&conn, &mut events, &s, "Reply with exactly: OK").await;
        println!("  turn 1: first text {f:?}, end {e:?}, {c} chunks");
        let (f, e, c) = turn(&conn, &mut events, &s, "Reply with exactly: OK again").await;
        println!("  turn 2: first text {f:?}, end {e:?}, {c} chunks");
    }
    conn.shutdown().await;
}
