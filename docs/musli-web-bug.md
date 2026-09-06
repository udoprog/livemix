# musli-web: unbreakable busy loop when a peer disconnects with a response still queued

**Version:** musli-web 0.4.8 (`crates/musli-web/src/ws.rs`)
**Not fixed by:** `9200731d5` "Fix busy loop when the websocket close deadline elapses"
**Severity:** one core pegged at ~97% indefinitely; the connection task never ends,
so whatever awaits it never returns.

This is a second busy loop of the same *class* as `9200731d5` — an arm of
`Select::poll` that is `Ready` on every poll — but on a different source, and
`9200731d5`'s escape hatch cannot fire. It was found while verifying that
`9200731d5` had fixed a downstream hang. It had not.

## Signature

A websocket connection task spins at ~93-97% CPU and never terminates. Observed
durations before we killed the processes: 222s, 235s, 210s. There is no upper
bound — it does not recover.

Stack samples land in `musli_web::ws::Server::run` and
`musli_web::ws::Server::handle_send`. `handle_send` dominates the samples but
cannot itself spin: both of its loops either make progress or break. It appears
constantly because `run` calls it once per iteration of the spinning loop.

## The state, read out of a live hung process

Read with gdb from a process that had been spinning for 118s, breaking at
`ws.rs:1600` inside `handle_send`:

    closing       = true
    socket_send   = false
    socket_flush  = true
    out.len       = 0
    outbound.len  = 1

## Why it cannot terminate

`Server::run` breaks only here:

    loop {
        if self.closing && self.out.is_empty() && self.outbound.is_empty() {
            break;
        }
        self.handle_send()?;
        ...
    }

With `outbound.len == 1` the break is unreachable. Three things then have to be
true at once, and all three are:

1. **`handle_send` cannot drain `outbound`.** Both its branches are gated on
   `self.socket_send`, which is `false`. So the queue that blocks the break is
   the queue `handle_send` is not permitted to touch.

2. **`socket_send` can only be set by `Output::Send`, which is unreachable.**
   `Select::poll` tests the arms in order, returning on the first `Ready`:

       close.poll(cx)                    -> Output::Close
       ping.poll(cx)                     -> Output::Ping
       socket.poll_next(cx)              -> Output::Recv        <-- returns here
       wants_socket_send && poll_ready   -> Output::Send        <-- never reached
       wants_socket_flush && poll_flush  -> Output::Flushed     <-- never reached
       set.poll_join_next(cx)            -> Output::Handle

   The peer is gone, so `poll_next` returns `Ready(None)` on every poll and
   short-circuits the send arm ahead of it. In `run`, `Output::Recv(None)` does
   `begin_closing(); continue;`, and `begin_closing` early-returns once
   `self.closing` is set — so from the second pass on the whole iteration is a
   no-op that immediately loops. Verified: a breakpoint on the
   `self.begin_closing()` inside `Output::Recv(None)` (`ws.rs:1202`) hits
   repeatedly, back to back.

3. **The close deadline cannot rescue it.** `9200731d5` made an elapsed
   deadline tear the connection down (`Output::Close` breaks when
   `self.closing`). That relies on `close_sleep` firing. It never does: because
   `Select` returns `Ready` on every poll, `Server::run`'s future never returns
   `Pending`, so on a current-thread runtime the task poll never completes and
   the timer driver never gets to run. The spin starves the very timer that
   would end it. This is why the hang is unbounded rather than the ~30s
   `CLOSE_TIMEOUT` the fix would otherwise impose.

   Measured, on a fourth hung process, reading `close_sleep` out of memory:

       close_sleep.deadline  = 80862.470482894   (monotonic)
       clock at the read     = 80918.09          (/proc/uptime)

   The deadline was **56 seconds in the past** and the `Sleep` was still
   pending — had it fired, `Output::Close` would have broken the loop at once.
   The same struct shows `driver: Handle::CurrentThread`, so no other thread
   could advance the wheel. An elapsed deadline that never fires is the timer
   driver never having run.

   This generalises beyond this bug: **a wind-down that depends on a timer
   cannot end a busy loop**, because a loop that never yields is exactly the
   condition under which the runtime cannot deliver one.

### An adjacent shape, not this defect

`set.poll_join_next(cx)` returns `Ready(None)` on an *empty* `JoinSet`, and the
`&& let Some(output)` guard then drops through to `Poll::Pending` — having
registered no waker for that arm. That is a stall shape rather than a spin
shape, and it is **not** what is happening here: `poll_next` returns at the
third arm on every pass, so the `JoinSet` arm is never reached at all, exactly
like the send and flush arms. Noted only because a reader looking for
unconditionally-`Ready` arms will find it too.

## The trigger

The peer's stream ends while `outbound` still holds a buffer — i.e. the client
disconnects after its request has been handled but before the response has been
written to the socket. That is ordinary client behaviour, not misuse.

## Reproducing

**Two traps, both of which will make this look like it does not reproduce:**

- **Do not loop sequentially.** The window needs the peer to go away while a
  write is still outstanding. Sequential runs of a fast test never open it. We
  ran 30 sequential iterations with zero hangs, which proved nothing: each
  process lived under a second.
- **Do not bound the process with `timeout`.** It kills the evidence before it
  can be captured. Detect the hang by watching for a test binary alive ~35s at
  high CPU instead.

What did reproduce, against a downstream test that stands a real server up
in-process and talks to it over a websocket: **12 concurrent streams** of the
same test binary, run under sustained `cargo build --workspace --tests` load.

    2 hangs in 285 iterations   (12 streams x 25)
    1 hang  in 335 iterations   (12 streams x 30)
    1 hang  in 277 iterations   (12 streams x 30)

All four hung processes showed the same five field values.

A minimal reproducer needs no load and no concurrency if you can drive the
precondition directly: accept a connection, have the handler queue a response
into `outbound`, then drop the client's TCP socket before the response is
flushed, and poll the server. `socket.poll_next` yields `Ready(None)` with
`outbound` non-empty and `socket_send == false`, and `Server::run` spins.

A watcher that catches it in situ, given a binary name to match:

    for p in /proc/[0-9]*; do
      exe=$(readlink "$p/exe" 2>/dev/null) || continue
      case "$exe" in "$DEPS"*) ;; *) continue ;; esac
      pid=${p#/proc/}
      read -r et cpu <<< "$(ps -o etimes=,pcpu= -p "$pid")"
      if [ "$et" -ge 35 ] && [ "${cpu%%.*}" -ge 80 ]; then
        eu-stack -p "$pid"
      fi
    done

## Suggested directions

Any one of these breaks the cycle; the first is the narrowest.

- **Do not let a finished stream mask the send and flush arms.** Once
  `poll_next` has returned `Ready(None)` once, record it and stop polling that
  arm, so `Output::Send` and `Output::Flushed` become reachable and `outbound`
  can drain (or fail) instead of pinning the loop.
- **Make the break reachable when the peer is gone.** A queued response cannot
  be delivered to a peer whose stream has ended, so `closing` plus an ended
  stream could discard `out`/`outbound` rather than waiting for them to empty.
- **Do not rely on a timer to escape a busy loop.** The `9200731d5` teardown
  cannot fire from inside a loop that never yields. A wind-down that has made no
  progress across an iteration should give up on its own, without needing the
  runtime to deliver a timer.

## Evidence

`/home/me/livemix-cli-hang-2026-09-06/` on the reporter's machine:

- `state-948850-server-fields.txt`, `state-1022731-server-fields.txt` — the
  five field values above, from gdb, on two separate hung processes.
- `state-1022731-close-sleep.txt`, `timer-starvation-measurement.txt` — the
  elapsed-but-pending `close_sleep` deadline.
- `recv-none-breakpoint-948850.txt` — repeated hits on `ws.rs:1202`.
- `gdb-bt-948850.txt` — full backtrace with source lines.
- `hangstack-818258-a.txt`, `-b.txt`, `hangstack-828763-final.txt`,
  `samples-818258/`, `samples-828763/` — `eu-stack` samples from two more.
- `iters.txt`, `iters-run3.txt`, `events.txt` — iteration logs and detections.
- `stress.sh`, `watch2.sh`, `load2.sh` — the harness.
