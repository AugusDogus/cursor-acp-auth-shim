package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"strings"
	"sync"
	"syscall"
)

const (
	realBinEnv    = "CURSOR_AGENT_REAL_BIN"
	apiKeyEnv     = "CURSOR_API_KEY"
	apiKeyInfoURL = "https://api.cursor.com/v0/me"
)

func runAccountProbe(apiKey string) (int, error) {
	command := exec.Command(
		"curl",
		"--fail",
		"--silent",
		"--show-error",
		"--connect-timeout",
		"2",
		"--max-time",
		"6",
		"--header",
		"@-",
		apiKeyInfoURL,
	)
	command.Stdin = strings.NewReader("Authorization: Bearer " + apiKey + "\n")
	command.Stdout = os.Stdout
	command.Stderr = os.Stderr

	err := command.Run()
	if err == nil {
		return 0, nil
	}
	var exitErr *exec.ExitError
	if errors.As(err, &exitErr) {
		return exitErr.ExitCode(), nil
	}
	return 1, fmt.Errorf("run Cursor API identity probe: %w", err)
}

type authenticateRequest struct {
	Method string          `json:"method"`
	Params json.RawMessage `json:"params"`
	ID     json.RawMessage `json:"id"`
}

type authenticateParams struct {
	MethodID string `json:"methodId"`
}

func authRequestID(line []byte) (json.RawMessage, bool) {
	var request authenticateRequest
	if err := json.Unmarshal(line, &request); err != nil {
		return nil, false
	}
	if request.Method != "authenticate" ||
		len(request.ID) == 0 ||
		bytes.Equal(bytes.TrimSpace(request.ID), []byte("null")) {
		return nil, false
	}

	var params authenticateParams
	if err := json.Unmarshal(request.Params, &params); err != nil {
		return nil, false
	}
	if params.MethodID != "cursor_login" {
		return nil, false
	}

	return request.ID, true
}

func writeLocked(mu *sync.Mutex, output io.Writer, bytes []byte) error {
	mu.Lock()
	defer mu.Unlock()
	_, err := output.Write(bytes)
	return err
}

func relayChildOutput(
	childOutput io.Reader,
	output io.Writer,
	mu *sync.Mutex,
) error {
	reader := bufio.NewReader(childOutput)
	for {
		line, err := reader.ReadBytes('\n')
		if len(line) > 0 {
			if writeErr := writeLocked(mu, output, line); writeErr != nil {
				return writeErr
			}
		}
		if errors.Is(err, io.EOF) {
			return nil
		}
		if err != nil {
			return err
		}
	}
}

func runProxy(realBin string, args []string) (int, error) {
	child := exec.Command(realBin, args...)
	child.Stderr = os.Stderr

	childInput, err := child.StdinPipe()
	if err != nil {
		return 1, fmt.Errorf("capture Cursor stdin: %w", err)
	}
	childOutput, err := child.StdoutPipe()
	if err != nil {
		return 1, fmt.Errorf("capture Cursor stdout: %w", err)
	}
	if err := child.Start(); err != nil {
		return 1, fmt.Errorf("start Cursor Agent: %w", err)
	}

	var outputMu sync.Mutex
	outputDone := make(chan error, 1)
	go func() {
		outputDone <- relayChildOutput(childOutput, os.Stdout, &outputMu)
	}()

	reader := bufio.NewReader(os.Stdin)
	for {
		line, readErr := reader.ReadBytes('\n')
		if len(line) > 0 {
			if id, shouldStub := authRequestID(line); shouldStub {
				response := make([]byte, 0, len(id)+40)
				response = append(response, `{"jsonrpc":"2.0","id":`...)
				response = append(response, id...)
				response = append(response, `,"result":{}}`...)
				response = append(response, '\n')
				if err := writeLocked(&outputMu, os.Stdout, response); err != nil {
					return 1, fmt.Errorf("write auth response: %w", err)
				}
			} else {
				if _, err := childInput.Write(line); err != nil {
					return 1, fmt.Errorf("relay request to Cursor: %w", err)
				}
			}
		}

		if errors.Is(readErr, io.EOF) {
			break
		}
		if readErr != nil {
			return 1, fmt.Errorf("read T3 request: %w", readErr)
		}
	}

	if err := childInput.Close(); err != nil {
		return 1, fmt.Errorf("close Cursor stdin: %w", err)
	}
	if err := <-outputDone; err != nil {
		return 1, fmt.Errorf("relay Cursor output: %w", err)
	}
	waitErr := child.Wait()
	if waitErr == nil {
		return 0, nil
	}

	var exitErr *exec.ExitError
	if errors.As(waitErr, &exitErr) {
		return exitErr.ExitCode(), nil
	}
	return 1, fmt.Errorf("wait for Cursor Agent: %w", waitErr)
}

func main() {
	realBin := os.Getenv(realBinEnv)
	if realBin == "" {
		realBin = "cursor-agent"
	}

	args := os.Args[1:]
	isACP := len(args) > 0 && args[0] == "acp"
	apiKey := os.Getenv(apiKeyEnv)
	hasAPIKey := apiKey != ""
	isAboutJSON := len(args) == 3 &&
		args[0] == "about" &&
		args[1] == "--format" &&
		args[2] == "json"

	if hasAPIKey && isAboutJSON {
		code, err := runAccountProbe(apiKey)
		if err != nil {
			fmt.Fprintf(os.Stderr, "Cursor API identity probe failed: %v\n", err)
			os.Exit(1)
		}
		os.Exit(code)
	}

	if !isACP || !hasAPIKey {
		path, err := exec.LookPath(realBin)
		if err != nil {
			fmt.Fprintf(os.Stderr, "failed to find Cursor Agent: %v\n", err)
			os.Exit(1)
		}
		if err := syscall.Exec(path, append([]string{realBin}, args...), os.Environ()); err != nil {
			fmt.Fprintf(os.Stderr, "failed to execute Cursor Agent: %v\n", err)
			os.Exit(1)
		}
	}

	code, err := runProxy(realBin, args)
	if err != nil {
		fmt.Fprintf(os.Stderr, "Cursor ACP shim failed: %v\n", err)
		os.Exit(1)
	}
	os.Exit(code)
}
