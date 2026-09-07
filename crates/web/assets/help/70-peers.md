id: peers
title: Peers
kind: reference
version: 0.0.0

Peers connect livemix instances on a local network. They can exchange MIDI,
audio and shared controllers.

## Connect two machines

1. On the remote machine, open **Settings > Address** and choose a fixed port
   reachable from your audio network.
2. Copy its key from **Settings > Network**.
3. On this machine, add a peer with the remote host, port and key.
4. Optionally enter a local display name.

Configure the connection on one side only. Once connected, both machines can
route signal to each other. The side that initiated it retries dropped
connections.

## Network access

Peer keys prevent accidental or unauthorized connections. They do not encrypt
the connection: the key and signal travel in clear text.

Use a trusted local network and keep keys private. Browser access has no
authentication; anyone who can reach that address can operate the mixer.

## Connection status

| Status | Meaning |
| --- | --- |
| Connecting | Establishing a connection. |
| Connected | Ready to route signal. |
| Not reachable | The remote machine or network is unavailable. Retrying automatically. |
| Refused | Check the key and whether both builds use a compatible protocol. |

Routes are kept while a peer is offline and restored when it returns.

## Route signal

A connected peer appears as a device in **Routing**. Its sending ports are
sources; its receiving ports are destinations. Connect them like local devices.

MIDI endpoints are offered independently of audio. Audio endpoints appear only
when both machines use the same sample rate; peer audio is not resampled.
Connections are saved as rules and survive restarts.

Separate device clocks can drift even at the same nominal sample rate.
Eventually this can cause dropped audio blocks. Use a shared clock where
possible and check audio health during monitoring.

For hardware mappings across machines, share the controller rather than only
routing its MIDI. See [MIDI](midi).

## UDP and buffering

The default signal transport is WebSocket. It delivers reliably, but a lost
packet delays later packets, which can increase monitoring latency.

Enable **UDP** on the receiving machine's Network page for a lower-latency
transport. Allow the displayed UDP port through that machine's firewall.

UDP can lose or reorder packets. If no packets arrive, the peer falls back to
WebSocket; the **Datagrams** indicator disappears. The log records the fallback.

Set **Jitter buffer** to wait for a chosen number of late blocks. More buffering
tolerates jitter but adds latency. Start with None on a stable local connection
and increase it if late blocks are being lost.

The loss counter separates missing, late and locally dropped blocks. It resets
on reconnection.

UDP address and port changes apply immediately. If the socket cannot open,
the settings page reports it and peers continue over WebSocket.

## Satellite mode

Enable **Settings > Address > Satellite mode** for a machine mainly used to
share connected devices. After restart, it opens on Routing instead of a mixer.

All mixing features remain available from the windows menu.
