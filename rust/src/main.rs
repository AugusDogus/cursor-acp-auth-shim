use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};

const REAL_BIN_ENV: &str = "CURSOR_AGENT_REAL_BIN";
const API_KEY_ENV: &str = "CURSOR_API_KEY";
const API_KEY_INFO_URL: &str = "https://api.cursor.com/v0/me";
const AUTH_PREFIX: &[u8] = concat!(
    "{\"jsonrpc\":\"2.0\",\"method\":\"authenticate\",\"params\":{",
    "\"methodId\":\"cursor_login\"},\"id\":",
)
.as_bytes();
const NO_HEADERS_SUFFIX: &[u8] = b"}";
const HEADERS_PREFIX: &[u8] = b",\"headers\":[]";
const TRACE_ID_PREFIX: &[u8] = b",\"traceId\":\"";
const SPAN_ID_PREFIX: &[u8] = b",\"spanId\":\"";
const SAMPLED_PREFIX: &[u8] = b",\"sampled\":";
const RESPONSE_PREFIX: &[u8] = b"{\"jsonrpc\":\"2.0\",\"id\":";
const RESPONSE_SUFFIX: &[u8] = b",\"result\":{}}\n";
const RESPONSE_CAPACITY: usize = 128;

fn strip_hex_field<'a>(
    value: &'a [u8],
    prefix: &[u8],
    expected_length: usize,
) -> Option<&'a [u8]> {
    let Some(remainder) = value.strip_prefix(prefix) else {
        return Some(value);
    };
    let (hex, remainder) = remainder.split_at_checked(expected_length)?;
    if !hex
        .iter()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return None;
    }
    remainder.strip_prefix(b"\"")
}

fn valid_suffix(suffix: &[u8]) -> bool {
    if suffix == NO_HEADERS_SUFFIX {
        return true;
    }
    let Some(suffix) = suffix.strip_prefix(HEADERS_PREFIX) else {
        return false;
    };
    let Some(suffix) = strip_hex_field(suffix, TRACE_ID_PREFIX, 32) else {
        return false;
    };
    let Some(suffix) = strip_hex_field(suffix, SPAN_ID_PREFIX, 16) else {
        return false;
    };
    let suffix = if let Some(remainder) = suffix.strip_prefix(SAMPLED_PREFIX) {
        if let Some(remainder) = remainder.strip_prefix(b"true") {
            remainder
        } else if let Some(remainder) = remainder.strip_prefix(b"false") {
            remainder
        } else {
            return false;
        }
    } else {
        suffix
    };
    suffix == NO_HEADERS_SUFFIX
}

fn authenticate_id(line: &[u8]) -> Option<&[u8]> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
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
    if !valid_suffix(suffix) {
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

fn run_account_probe(api_key: &OsStr) -> io::Result<i32> {
    let mut child = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "2",
            "--max-time",
            "6",
            "--header",
            "@-",
            API_KEY_INFO_URL,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;

    let mut child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("failed to capture Cursor API stdin"))?;
    child_stdin.write_all(b"Authorization: Bearer ")?;
    child_stdin.write_all(api_key.as_bytes())?;
    child_stdin.write_all(b"\n")?;
    drop(child_stdin);

    let status = child.wait()?;
    Ok(status.code().unwrap_or(1))
}

fn main() -> ExitCode {
    let real_bin = env::var_os(REAL_BIN_ENV).unwrap_or_else(|| OsString::from("cursor-agent"));
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let is_acp = args.first().is_some_and(|arg| arg == "acp");
    let api_key = env::var_os(API_KEY_ENV).filter(|key| !key.is_empty());
    let has_api_key = api_key.is_some();
    let is_about_json = args.as_slice() == ["about", "--format", "json"];

    if has_api_key && is_about_json {
        return match api_key.as_deref().map(run_account_probe) {
            Some(Ok(code)) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
            Some(Err(error)) => {
                eprintln!("Cursor API identity probe failed: {error}");
                ExitCode::FAILURE
            }
            None => ExitCode::FAILURE,
        };
    }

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
