#define _GNU_SOURCE

#include <errno.h>
#include <fcntl.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define REAL_BIN_ENV "CURSOR_AGENT_REAL_BIN"
#define API_KEY_ENV "CURSOR_API_KEY"

extern char **environ;

static int write_all(int fd, const char *bytes, size_t length) {
  size_t written = 0;
  while (written < length) {
    ssize_t result = write(fd, bytes + written, length - written);
    if (result < 0) {
      if (errno == EINTR) {
        continue;
      }
      return -1;
    }
    if (result == 0) {
      errno = EIO;
      return -1;
    }
    written += (size_t)result;
  }
  return 0;
}

static bool matches_suffix(const char *line, size_t length, size_t cursor) {
  static const char no_headers[] = "}";
  static const char with_headers[] = ",\"headers\":[]}";

  if (length > cursor && line[length - 1] == '\n') {
    length--;
  }
  size_t remaining = length - cursor;
  return (remaining == sizeof(no_headers) - 1 &&
          memcmp(line + cursor, no_headers, remaining) == 0) ||
         (remaining == sizeof(with_headers) - 1 &&
          memcmp(line + cursor, with_headers, remaining) == 0);
}

static bool authenticate_id(const char *line, size_t length, const char **id,
                            size_t *id_length) {
  static const char prefix[] =
      "{\"jsonrpc\":\"2.0\",\"method\":\"authenticate\",\"params\":{"
      "\"methodId\":\"cursor_login\"},\"id\":";
  size_t cursor = sizeof(prefix) - 1;

  if (length <= cursor || memcmp(line, prefix, cursor) != 0) {
    return false;
  }

  size_t id_start = cursor;
  if (line[cursor] == '"') {
    cursor++;
    size_t digits_start = cursor;
    while (cursor < length && line[cursor] >= '0' && line[cursor] <= '9') {
      cursor++;
    }
    if (cursor == digits_start || cursor >= length || line[cursor] != '"') {
      return false;
    }
    cursor++;
  } else {
    size_t digits_start = cursor;
    while (cursor < length && line[cursor] >= '0' && line[cursor] <= '9') {
      cursor++;
    }
    if (cursor == digits_start) {
      return false;
    }
  }

  if (!matches_suffix(line, length, cursor)) {
    return false;
  }

  *id = line + id_start;
  *id_length = cursor - id_start;
  return true;
}

static int stub_authenticate(const char *line, size_t length) {
  const char *id = NULL;
  size_t id_length = 0;
  if (!authenticate_id(line, length, &id, &id_length)) {
    return 0;
  }

  static const char prefix[] = "{\"jsonrpc\":\"2.0\",\"id\":";
  static const char suffix[] = ",\"result\":{}}\n";
  size_t response_length = sizeof(prefix) - 1 + id_length + sizeof(suffix) - 1;
  char response[128];
  if (response_length > sizeof(response)) {
    return 0;
  }

  char *cursor = response;
  memcpy(cursor, prefix, sizeof(prefix) - 1);
  cursor += sizeof(prefix) - 1;
  memcpy(cursor, id, id_length);
  cursor += id_length;
  memcpy(cursor, suffix, sizeof(suffix) - 1);

  int result = write_all(STDOUT_FILENO, response, response_length);
  return result == 0 ? 1 : -1;
}

static int wait_for_child(pid_t child) {
  int status = 0;
  while (waitpid(child, &status, 0) < 0) {
    if (errno != EINTR) {
      perror("wait for Cursor Agent");
      return 1;
    }
  }
  if (WIFEXITED(status)) {
    return WEXITSTATUS(status);
  }
  if (WIFSIGNALED(status)) {
    return 128 + WTERMSIG(status);
  }
  return 1;
}

static int run_proxy(const char *real_bin, char **child_argv) {
  int input_pipe[2];
  if (pipe2(input_pipe, O_CLOEXEC) < 0) {
    perror("create Cursor stdin pipe");
    return 1;
  }

  posix_spawn_file_actions_t actions;
  int action_result = posix_spawn_file_actions_init(&actions);
  if (action_result != 0) {
    errno = action_result;
    perror("initialize Cursor spawn actions");
    close(input_pipe[0]);
    close(input_pipe[1]);
    return 1;
  }
  action_result =
      posix_spawn_file_actions_adddup2(&actions, input_pipe[0], STDIN_FILENO);
  if (action_result == 0) {
    action_result = posix_spawn_file_actions_addclose(&actions, input_pipe[0]);
  }
  if (action_result == 0) {
    action_result = posix_spawn_file_actions_addclose(&actions, input_pipe[1]);
  }
  if (action_result != 0) {
    errno = action_result;
    perror("configure Cursor spawn actions");
    posix_spawn_file_actions_destroy(&actions);
    close(input_pipe[0]);
    close(input_pipe[1]);
    return 1;
  }

  pid_t child = 0;
  int spawn_result =
      posix_spawnp(&child, real_bin, &actions, NULL, child_argv, environ);
  posix_spawn_file_actions_destroy(&actions);
  close(input_pipe[0]);
  if (spawn_result != 0) {
    errno = spawn_result;
    perror("spawn Cursor Agent");
    close(input_pipe[1]);
    return spawn_result == ENOENT ? 127 : 126;
  }

  char *line = NULL;
  size_t capacity = 0;
  bool stubbed = false;
  int result = 0;

  for (;;) {
    ssize_t length = getline(&line, &capacity, stdin);
    if (length < 0) {
      if (ferror(stdin)) {
        perror("read T3 request");
        result = 1;
      }
      break;
    }

    if (!stubbed) {
      int stub_result = stub_authenticate(line, (size_t)length);
      if (stub_result < 0) {
        fputs("write authentication response failed\n", stderr);
        result = 1;
        break;
      }
      if (stub_result > 0) {
        stubbed = true;
        continue;
      }
    }

    if (write_all(input_pipe[1], line, (size_t)length) < 0) {
      if (errno != EPIPE) {
        perror("relay request to Cursor");
      }
      result = 1;
      break;
    }
  }

  free(line);
  close(input_pipe[1]);
  int child_result = wait_for_child(child);
  return result == 0 ? child_result : result;
}

int main(int argc, char **argv) {
  const char *real_bin = getenv(REAL_BIN_ENV);
  if (real_bin == NULL || real_bin[0] == '\0') {
    real_bin = "cursor-agent";
  }

  const char *api_key = getenv(API_KEY_ENV);
  bool has_api_key = api_key != NULL && api_key[0] != '\0';
  bool is_acp = argc > 1 && strcmp(argv[1], "acp") == 0;
  argv[0] = (char *)real_bin;

  if (!is_acp || !has_api_key) {
    execvp(real_bin, argv);
    int exec_error = errno;
    perror("execute Cursor Agent");
    return exec_error == ENOENT ? 127 : 126;
  }

  return run_proxy(real_bin, argv);
}
