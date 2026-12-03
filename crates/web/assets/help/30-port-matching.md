id: port-matching
title: Port matching
kind: reference
version: 0.0.0

Connection rules restore routes automatically when devices reconnect or
applications restart. They match stable properties—such as a device or port
name—rather than temporary system IDs that change every time you unplug a device
or relaunch an app.

There are two kinds of rule:

- A **device rule** connects a whole device to a strip. It matches the device
  by its own properties, such as its name, and spreads the device's channels
  over the strip for you.
- A **port rule** connects the ports it matches to one channel of a strip. Use
  port rules when a device should be connected some other way, such as with
  left and right swapped.

## Connect a device

Open **Routing** and click where a device and a livemix port meet. With both
the device and the strip collapsed, livemix saves one device rule for the
whole device.

Expand a device or strip to route individual channels. Clicking a single
channel saves port rules for just that channel.

Try the matrix below. These examples do not change your running mix.

```livemix
routing
```

| Connection | Action |
| --- | --- |
| Disconnected | Click to connect and save a rule. |
| Connected by livemix | Click to remove the connection's rule. |
| Question mark | An external connection. Click to save it as a livemix rule. |
| Connected by a broader rule | Click to open Rules and edit the shared rule. |
| One channel of a device rule | Click to change just that channel. The device rule becomes port rules first. |

External connections carry signal, but livemix will not restore them unless
you save a rule. A broader rule can connect several ports; changing one cell
must not silently remove its other connections.

Right-click any grid cell and choose **Show rules** to see every rule that
matches that connection—including disabled rules or device rules currently
overridden by port rules. Any rule that is not applying explains why.

## How a device is spread over a strip

A device rule has a layout. **Auto** fits the device to the strip:

| Device | Strip | Connects |
| --- | --- | --- |
| Stereo | Stereo | Left to left, right to right. |
| Mono | Stereo | The one channel to both sides. |
| Stereo or wider | Mono | Every channel, mixed together. |
| Wider than stereo | Stereo | The first two channels. |

**From channel** starts at a channel of your choice instead. A mono strip
takes that one channel. A stereo strip takes it and the next one, or the same
channel on both sides when it is the device's last.

For example, an interface with a microphone on input 1 and a guitar on input
2 can feed two mono strips: give one strip a device rule from channel 1 and
the other a device rule from channel 2.

Channels are counted in speaker order (front left, front right, and so on),
then by port name, with numbers counted as numbers: `capture_2` comes before
`capture_10`.

## When port rules take over

When a port rule on one of a strip's audio channels connects a device, that
strip's device rules leave the device alone. The port rules then decide
everything about how that device reaches that strip. Other strips are not
affected.

To change one channel of a device that a device rule connects, click that
channel in **Routing**, or open the rule in **Rules** and use **Set channels
by hand**. The device's connections become port rules you can change one at
a time.

Device rules connect audio only. MIDI devices are always connected with port
rules.

## Inspect properties

Open **Inspector** to see devices, their ports and their properties.
A rule can match properties from both a port and its parent node.

Open a device in this example to inspect its properties.

```livemix
inspector
```

For example, this rule matches Firefox ports whose names start with
`output_`:

```text
node.name = "Firefox" and port.name ~ "^output_"
```

Use the actual properties shown by Inspector; application and device names
vary between systems.

## Write or edit a rule

Right-click a strip's name and choose **Rules**. Each strip starts with its
**Devices**, the device rules that connect whole devices to it. After them,
each audio channel and MIDI endpoint has its own port rules.

1. Use **Add a device rule** or **Add a port rule**.
2. Enter a matching expression.
3. Open the count beside it to see what it connects now.
4. For a port rule, use **+** beside a matched property to narrow the
   expression.

A device rule matches a device's own properties, such as `node.name`. Port
properties, such as `port.name`, never match a device rule. Choose its layout
beside the expression.

Errors appear beneath the expression. A valid rule with no current matches can
still connect a device when it returns.

Disable a rule to disconnect it while keeping the expression. Remove it to
delete its connections and expression. **Reapply** recreates its connections
when the matches look right but a link is missing.

## Disconnect a strip

A Bluetooth headset is the reason to disconnect a strip. A headset can only
pick up its microphone in its headset mode, and in that mode it plays back in
mono at a lower quality. While a strip is connected to the headset's
microphone, the headset stays in headset mode. Disconnect that strip when you
are done talking, and after a couple of seconds the headset goes back to full
quality playback. Connect it again when you need the microphone.

Most strips never need this, so the switch is hidden by default. Turn on
**Disconnect switch** in a strip's settings to enable it. The strip's settings
then start with **Connected**, its menu gets a **Connected** row, the
**Connected** control can be placed on the strip from its layout, and the
desktop panel shows a switch for it.

Switching a strip to **Disconnected** drops every connection it has at once.
All of its rules stop connecting, as if each were disabled, and the connections
it already has are taken down. The fader, mute and effects keep working.

Switch it back to **Connected** to make the same connections again. Each rule
keeps its own on or off setting, so the strip comes back exactly as it was. A
disconnected strip is shown dimmed with a **Disconnected** mark. Turning
**Disconnect switch** off connects the strip again.

Try editing a rule here:

```livemix
rules
```

## Comparison operators

| Expression | Matches when |
| --- | --- |
| `key = "value"` | The property equals the value. |
| `key != "value"` | The property differs or is absent. |
| `key ~ "pattern"` | A regular expression matches the property's value. |
| `key !~ "pattern"` | The expression does not match, or the property is absent. |
| `key is set` | The property is present, including an empty value. |
| `key is unset` | The property is absent. |

A missing property differs from an empty string. To require a property but
exclude one value, combine the checks:

```text
media.class is set and media.class != "Audio"
```

## Combine conditions

Use `and`, `or` and `not`. Precedence is `not`, then `and`, then `or`;
parentheses change the grouping.

```text
node.name = "Firefox" and (port.name = "output_FL" or port.name = "output_FR")
```

`true` matches everything; `false` matches nothing. Empty text is invalid.

Aliases are accepted: `==` for `=`, `&&` for `and`, `||` for `or`,
`!` for `not`, and `is not set` for `is unset`. Keywords are
case-insensitive.

## Quoting and patterns

Values require single or double quotes. Property names can be bare when they
start with a letter or underscore and contain only letters, digits,
underscores, dots, hyphens or colons. Quote other names, including keywords.

```text
node.description = 'Bob"s microphone'
"custom property" = "1"
```

Supported escapes are `\\`, `\"`, `\'`, `\n`, `\r`, `\t`,
`\0` and Unicode codepoints such as `\u{7f}`. Double backslashes in paths
and regular expressions.

Patterns match anywhere in a value unless anchored with `^` and `$`:

```text
port.name ~ "^capture_(FL|FR)$"
```

Regular-expression character classes are ASCII-only. Backreferences,
lookaround and Unicode property classes such as `\p{...}` are unavailable.
Invalid patterns produce an error.

## Saved expressions

livemix normalizes expressions when saving them. Equivalent spellings may
change, and unnecessary parentheses are removed.

| Entered | Saved |
| --- | --- |
| `a == "1"` | `a = "1"` |
| `not a = "1"` | `a != "1"` |
| `a is not set` | `a is unset` |
| `a is not unset` | `a is set` |
| `a = "1" && b = "2"` | `a = "1" and b = "2"` |

## Common properties

| Property | Example |
| --- | --- |
| `node.name` | `alsa_output.pci-0000_00_1f.3.analog-stereo` |
| `node.description` | `Built-in Audio Analog Stereo` |
| `node.nick` | `Built-in Audio` |
| `media.class` | `Audio/Sink`, `Stream/Output/Audio` |
| `application.name` | `Firefox` |
| `object.path` | `alsa:pcm:0:front:0:playback` |
| `device.description` | `Built-in Audio` |
| `port.name` | `playback_FL`, `capture_1` |
| `port.alias` | `Built-in Audio:playback_FL` |
| `port.id` | `0` |
| `audio.channel` | `FL`, `FR`, `MONO` |
| `format.dsp` | `32 bit float mono audio` |

## Examples

```text
# A whole device, written as a device rule.
node.name = "alsa_input.usb-Focusrite_Scarlett_2i2_USB-00.analog-stereo"

# Both channels of one device.
node.name = "alsa_output.pci-0000_00_1f.3.analog-stereo"

# Browser audio streams.
application.name ~ "^(Firefox|Chromium)$" and media.class = "Stream/Output/Audio"

# Left audio channels.
audio.channel = "FL"

# Interface capture ports, allowing a suffix in the device description.
node.description ~ "^Scarlett 2i2" and port.name ~ "^capture_[0-9]+$"

# Application outputs except monitor ports.
application.name = "Ardour" and port.name !~ "^monitor_"
```
