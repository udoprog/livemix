id: port-matching
title: Port matching
kind: reference
version: 0.0.0

Connection rules restore routes when devices reconnect or applications restart.
They match published properties, such as a device or port name, rather than
temporary object identifiers.

## Connect a device

Open **Routing** and click where a device and a livemix port meet. livemix
creates the matching rules for that connection.

Expand a device or strip to route individual channels. A collapsed stereo
connection pairs left with left and right with right.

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

External connections carry signal, but livemix will not restore them unless
you save a rule. A broader rule can connect several ports; changing one cell
must not silently remove its other connections.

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

Right-click a strip's name and choose **Rules**. Each audio channel and MIDI
endpoint has its own rules.

1. Use **+** to add a rule.
2. Enter a matching expression.
3. Check **Matches now** for the ports it selects.
4. Use **+** beside a matched property to narrow the expression.

Errors appear beneath the expression. A valid rule with no current matches can
still connect a device when it returns.

Disable a rule to disconnect it while keeping the expression. Remove it to
delete its connections and expression. **Reapply** recreates its connections
when the matches look right but a link is missing.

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
