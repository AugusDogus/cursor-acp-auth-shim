use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};

const REAL_BIN_ENV: &str = "CURSOR_AGENT_REAL_BIN";
const API_KEY_ENV: &str = "CURSOR_API_KEY";
const AUTH_PREFIX: &[u8] = concat!(
    "{\"jsonrpc\":\"2.0\",\"method\":\"authenticate\",\"params\":{",
    "\"methodId\":\"cursor_login\"},\"id\":",
)
.as_bytes();
const NO_HEADERS_SUFFIX: &[u8] = b"}";
const HEADERS_SUFFIX: &[u8] = b",\"headers\":[]}";
const RESPONSE_PREFIX: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":";
const RESPONSE_SUFFIX: &[u8] = b",\"result\":{}}\n";
const RESPONSE_CAPACITY: usize = 128;

fn authenticate_id(line: &[u8]) -> Option<&[u8]> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let remainder = line.strip_prefix(AUTH_PREFIX)?;
    let (&first, _) = remainder.split_first()?;

    let id_length = if first == b'"' {
        let digit_count = remainder[1..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digit_count == 0 || remainder.get(digit_count + 1) != Some(&b'"') {
            return None;
        }
        digit_count + 2
    } else {
        let digit_count = remainder
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digit_count == 0 {
            return None;
        }
        digit_count
    };

    let (id, suffix) = remainder.split_at(id_length);
    if suffix != NO_HEADERS_SUFFIX && suffix != HEADERS_SUFFIX {
        return None;
    }
    if RESPONSE_PREFIX.len() + id.len() + RESPONSE_SUFFIX.len() > RESPONSE_CAPACITY {
        return None;
    }
    Some(id)
}

fn write_response(id: &[u8]) -> io::Result<()> {
    let mut response = [0_u8; RESPONSE_CAPACITY];
    let mut cursor = 0;
    for part in [RESPONSE_PREFIX, id, RESPONSE_SUFFIX] {
        let end = cursor + part.len();
        response[cursor..end].copy_from_slice(part);
        cursor = end;
    }

    let mut stdout = io::stdout().lock();
    stdout.write_all(&response[..cursor])?;
    stdout.flush()
}

fn run_proxy(real_bin: &OsStr, args: &[OsString]) -> io::Result<i32> {
    let mut child = Command::new(real_bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;

    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("failed to capture Cursor stdin"))?;

    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut line = Vec::with_capacity(256);

    loop {
        line.clear();
        let bytes_read = reader.read_until(b'\n', &mut line)?;
        if bytes_read == 0 {
            break;
        }

        if let Some(id) = authenticate_id(&line) {
            write_response(id)?;
            io::copy(&mut reader, &mut child_stdin)?;
            break;
        } else {
            child_stdin.write_all(&line)?;
        }
    }

    drop(child_stdin);
    let status = child.wait()?;

    Ok(status.code().unwrap_or(1))
}

fn main() -> ExitCode {
    let real_bin = env::var_os(REAL_BIN_ENV).unwrap_or_else(|| OsString::from("cursor-agent"));
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let is_acp = args.first().is_some_and(|arg| arg == "acp");
    let has_api_key = env::var_os(API_KEY_ENV).is_some_and(|key| !key.is_empty());

    if !is_acp || !has_api_key {
        let error = Command::new(&real_bin).args(&args).exec();
        eprintln!("failed to execute Cursor Agent: {error}");
        return ExitCode::FAILURE;
    }

    match run_proxy(&real_bin, &args) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            eprintln!("Cursor ACP shim failed: {error}");
            ExitCode::FAILURE
        }
    }
}
