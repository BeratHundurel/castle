use std::{process::Stdio, time::Duration};

use anyhow::{Context, Result};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

fn start_server() -> Result<Child> {
    Ok(Command::new(env!("CARGO_BIN_EXE_castle-mcp"))
        .args(["--database", ":memory:"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()?)
}

async fn initialize(child: &mut Child) -> Result<(ChildStdin, BufReader<ChildStdout>)> {
    let mut input = child.stdin.take().context("missing stdin")?;
    let mut output = BufReader::new(child.stdout.take().context("missing stdout")?);
    input.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{},\"clientInfo\":{\"name\":\"castle-agent-test\",\"version\":\"1\"}}}\n").await?;
    let mut line = String::new();
    timeout(Duration::from_secs(20), output.read_line(&mut line)).await??;
    let response: serde_json::Value = serde_json::from_str(&line)?;
    assert_eq!(response["id"], 1);
    assert!(response.get("result").is_some(), "{response}");
    input
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await?;
    Ok((input, output))
}

#[tokio::test]
async fn exits_when_client_disconnects_before_initialization() -> Result<()> {
    let mut child = start_server()?;
    drop(child.stdin.take());
    timeout(Duration::from_secs(20), child.wait()).await??;
    Ok(())
}

#[tokio::test]
async fn exits_when_initialized_client_closes_stdin() -> Result<()> {
    let mut child = start_server()?;
    let (input, _output) = initialize(&mut child).await?;
    drop(input);
    let status = timeout(Duration::from_secs(5), child.wait()).await??;
    assert!(status.success(), "{status}");
    Ok(())
}

#[tokio::test]
async fn exits_when_response_pipe_breaks_with_stdin_still_open() -> Result<()> {
    let mut child = start_server()?;
    let (mut input, output) = initialize(&mut child).await?;
    drop(output);
    input
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n")
        .await?;
    timeout(Duration::from_secs(5), child.wait())
        .await
        .context("server remained alive after its response pipe closed")??;
    drop(input);
    Ok(())
}
