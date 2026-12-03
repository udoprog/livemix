id: remote-control
title: Command line and HTTP API
kind: reference
version: 0.0.0

Every control you can change in the mixer can also be changed from a
terminal with `livemixctl`, or by another program over HTTP. Both name a
control the same way, by its **address**.

## Addresses

An address is the thing a control belongs to, a slash, and the control:

- `Ch 1/gain` is the fader of the input strip called Ch 1.
- `bus:main/mute` is the mute of the bus called main. Put the kind in front
  when two things share a name: `in:`, `out:`, `bus:`, `send:`, `dca:`,
  `fx:` or `track:`.
- `Ch 1/compressor/threshold` is a setting of the compressor on Ch 1. An
  effect is named after the strip it sits on.
- `route/Ch 1 to main` is the routing connection (crossing) from Ch 1 into main.
- Every crossing of the routing matrix has an address too. Sends, bus outputs
  and direct outs are listed under Routing, a strip's connections to the
  machine's devices under the strip, and an effect's key, tap and chain
  connections under the effect. Each crossing is listed both for the whole strip
  and channel by channel.
- `global/play`, `global/stop` and `global/midi-panic` are the transport and
  the MIDI panic button.

Listings also print an exact form of each address, such as
`in:AAAAAAAAAAE/gain`. It keeps working after a strip is renamed, so use it in
scripts.

Values are written the way they read: `-6`, `-6 dB` or `-inf` for a level,
`on` or `off` for a switch, `440 Hz` for a frequency, and a choice by its
name, such as `shelf`. A value outside the control's range is refused rather
than cut short.

## livemixctl

On Linux, `livemixctl` finds the livemix running on this desktop by itself.
Otherwise, or to reach one on another machine, add `--url host:port` with the
address shown in **Settings > Address**, or set `LIVEMIX_URL`.

| Command | What it does |
| --- | --- |
| `livemixctl list` | Everything with controls: inputs, outputs, buses, sends, DCAs, effects, tracks, routing and the desk. |
| `livemixctl list --kind bus` | Only one kind of thing. |
| `livemixctl params 'Ch 1'` | Each control on Ch 1 and its effects, with its current value, range and address. |
| `livemixctl get 'Ch 1/gain'` | Print a control's current value. |
| `livemixctl set 'Ch 1/gain' -6` | Set a control's value. |
| `livemixctl toggle 'Ch 1/mute'` | Flip a switch, or press a button such as `global/midi-panic`. |
| `livemixctl set 'Ch 1' --gain -6 --mute` | Change a strip's fader, mute, solo and balance in one go. |

Put names with spaces in quotes. `livemixctl --help` and
`livemixctl <command> --help` describe every option.

## HTTP API

Turn on **Settings > Address > HTTP API** to answer HTTP requests at `/api/`
on the address livemix listens on. It applies at once and is off until you
turn it on. While it is off, every request below `/api/` is answered with
404.

**The HTTP API has no password.** Like the browser interface, anyone who can
reach the address can change your mix. Keep livemix on localhost or a
network you trust. Requests from web pages on other sites are refused.

| Request | What it does |
| --- | --- |
| `GET /api/entities` | Everything with controls, and each control. Add `?kind=input` for one kind. |
| `GET /api/entities/{name}` | One entity and its controls, such as `/api/entities/Ch%201`. |
| `GET /api/params/{address}` | One control. |
| `PUT /api/params/{address}` | Set a control's value. Send `{"value": -6}`, `{"value": "on"}` or `{"value": "-6 dB"}`. |
| `POST /api/toggle/{address}` | Flip a switch or press a button. |

Write a space in an address as `%20`. Every answer is JSON. Each control is
returned like this:

```
{"address":"in:AAAAAAAAAAE/gain","name":"gain","kind":"number",
 "value":-6.0,"min":-144.0,"max":12.0,"unit":"dB","text":"-6.0 dB"}
```

`kind` is `switch` (value 0 or 1), `trigger` (a button), `number` or `choice`
(with its `choices`). A failed request answers 400 when the value is wrong,
404 when nothing has that address, and a JSON `error` saying why.

For example, with livemix listening on `localhost:8140`:

```
curl -X PUT -d '{"value": -10}' http://localhost:8140/api/params/Ch%201/gain
curl -X POST http://localhost:8140/api/toggle/global/play
```
