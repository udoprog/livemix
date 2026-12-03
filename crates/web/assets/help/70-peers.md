id: peers
title: Networking
kind: reference
version: 0.0.0

Use a MIDI controller connected to one machine to operate livemix on another.
Controller sharing transports its input over the local network and returns
feedback for motorised faders and lights. The receiving machine can map the
shared controller like a local one.

Each connected livemix instance is called a **peer**. Peers can also exchange
musical MIDI events and audio through Routing.

## Connect two machines

1. On the machine connected to the controller, open **Settings > Address** and
   choose a network interface and fixed port reachable from the other machine.
2. Copy its key from **Settings > Network**.
3. On the machine you want to control, open **Settings > Network** and choose
   **Add a peer**. Enter the other machine's address as host and port, such as
   **stage-pc:8140**, and paste its key.
4. Optionally enter a local display name, then press the tick to add it.

![Settings > Network, adding a peer called Stage](peers-network.webp)

Configure the connection on one side only. Once connected, both machines can
share controllers and route signal to each other. The side that initiated it
retries dropped connections.

## Use a controller from another machine

1. On the machine connected to the hardware, open **Controllers** and set up
   the controller's protocol and hardware connections as described in [MIDI](midi).
2. Enable **Sharing** in that controller's settings.
3. On the machine you want to control, open **Controllers**, find the controller
   under **Shared by other machines** and enable listening.
4. Create mappings on the receiving machine as you would for a local controller.
5. If the controller has **Feedback** enabled, use **Drive** on the receiving
   machine to send feedback to the hardware.

Sharing preserves the controller's identity for mappings. Several machines
can listen to one controller, but only one can **Drive** its feedback at a time.
The first machine to request feedback holds it until it releases it or
disconnects. This prevents conflicting positions being sent to motorised faders.
A shared controller remains listed as unavailable while its peer is offline.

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

Routing MIDI here carries musical events. Use controller sharing above for
hardware mappings across machines.

## UDP and buffering

The default signal transport is WebSocket. It delivers reliably, but a lost
packet delays later packets, which can increase monitoring latency.

Enable **UDP** on the receiving machine's Network page for a lower-latency
transport. Allow the displayed UDP port through that machine's firewall.

UDP can lose or reorder packets. If no packets arrive, the peer falls back to
WebSocket; the **Datagrams** indicator disappears. The log records the fallback.

Network packets do not always arrive at perfectly even intervals. Set **Jitter
buffer** to wait for a chosen number of late blocks before playing them: more
buffering smooths out uneven arrival times at the cost of extra latency. Start
with None on a stable local connection and increase it if late blocks are being
lost.

The loss counter separates missing, late and locally dropped blocks. It resets
on reconnection.

UDP address and port changes apply immediately. If the socket cannot open,
the settings page reports it and peers continue over WebSocket.

## Satellite mode

Enable **Settings > Address > Satellite mode** for a machine mainly used to
share connected devices. After restart, it opens on Routing instead of a mixer.

All mixing features remain available from the windows menu.
