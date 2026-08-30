id: port-matching
title: Port matching
kind: reference
version: 0.0.0

A graph link names *what to connect to*, and that name has to outlive the port
it was written against. An interface unplugged and plugged back in is a new node
with new identifiers, and a restarted application is a new node again. The only
thing that survives is what an object says about itself: its PipeWire
properties.

A **rule** is a true-or-false expression over those properties, written in a
small language:

```text
node.name = "Firefox" and port.name ~ "^output_"
```

A rule is matched against the properties of a port **and** of the node that owns
it, together, so one rule can name both the application and the channel.

## The graph on this page

Everything below is written against a made-up machine that only exists on this
page: a built-in output, an audio interface, and two applications playing
through it. These are the nodes the examples name, so anything here can be typed
into the rule below it and seen to match.

Open a node to see the properties it announced itself with. That is where every
name a rule uses comes from.

```livemix
inspector
```

## Try writing one

This is livemix's own rules window, on the desk above. **Add** a rule to a
channel, write it, and watch what it matches on each keystroke. Nothing here
touches the mixer running on this machine.

```livemix
rules
```

## Where the answer shows up

A rule is not a setting that sits somewhere on its own. What it *is* is a link
on the matrix, made when something the rule names appears and taken down when it
goes. Below is the same made-up machine, wired to livemix's inputs, since a rule
naming Firefox is a rule about something feeding livemix.

Each device is a row, and the ticks along it are the links themselves. A rule
makes those same ticks with nobody pressing them.

Both sides collapse. A device is one row until it is opened into the ports it
publishes, and one of livemix's strips is one column until it is opened into its
channels. Press the name at the head of either to open it. A tick where two
collapsed things meet wires them the obvious way: a stereo device into a stereo
strip puts FL on the left and FR on the right, and either side on its own
reaches the whole of the other. Open a side to be exact about it.

```livemix
routing
```

A **question mark** is a third answer, and the one worth knowing. It means
something that is not livemix wired that pairing: a patchbay, `pw-link`, or a
desktop putting a device back where it was. The signal really is travelling, but
livemix will not restore it once that device goes, because nothing here asked
for it. Press the question mark to write the rule that does. From then on the
link is livemix's, and it comes back on its own.

## Where a rule lives

There is one rule per link, and a link is one channel of one livemix port. So a
stereo port has two sets of rules, exactly as its two sides are two ports
everywhere else. A press on the collapsed column writes one rule on each of
them, and opening the column out is how they are read back and edited one at a
time.

They are written in the **rules window**, reached from the button in a links
window's titlebar. Each rule is a line of text. Under it is the error, if the
line does not parse, and under that the ports it matches right now, re-checked
on every keystroke. A rule that lists nothing is not necessarily wrong, since
naming a currently unplugged device is the whole point of writing one, but it is
the fastest way to spot a typo in a pattern.

A rule can be turned off without being unwritten. Removing it removes every link
it made.

The matrix still ticks one cell at a time. A press on an empty cell writes the
rule that names exactly that port (`node.name = "..." and port.name = "..."`),
and a press on a cell it wrote takes it away again. A cell reached by a
*broader* rule is drawn differently and does not untick: what made that
connection names other ports too, and quietly deleting or narrowing it is not
something a checkbox should do. Pressing it opens the rules window instead.

## What the matrix leaves out

Two kinds of port are missing, and only two. livemix's own ports, since those
are the strips being patched rather than something to patch them to. And ports
carrying what a desk cannot take: a PipeWire graph holds video and control ports
as well.

**MIDI is carried**, since a keyboard or a control surface is exactly what the
matrix exists to find. Everything else that is audio or MIDI appears, with all
of its properties, whether or not they look useful.

## Comparisons

| Written | Matches when |
| --- | --- |
| `key = "value"` | the property is present and is exactly `value` |
| `key != "value"` | it is not, including when the property is absent |
| `key ~ "pattern"` | the property is present and the pattern is found in it |
| `key !~ "pattern"` | it is not, including when the property is absent |
| `key is set` | the property is present, whatever it says |
| `key is unset` | the property is absent |

`==` is accepted for `=`, and `is not set` for `is unset`. They are the same
comparison, and the rule is written back in the first spelling.

## Combining

`and`, `or` and `not`, in the usual precedence: `not` binds tightest, then
`and`, then `or`. Parentheses group.

```text
node.name = "Firefox" and (port.name = "output_FL" or port.name = "output_FR")
```

`&&`, `||` and `!` are accepted as `and`, `or` and `not`, and keywords may be
written in any case (`AND` is `and`). A property that happens to be spelled like
a keyword is written in quotes: `"is" = "1"`.

Two constants: `true` matches everything and `false` matches nothing. They let a
rule say either without a placeholder comparison.

An empty rule is not one of them. Text with no rule in it does not parse, since
a link with nothing said about it would match the entire graph.

## Absent properties

A property that is not there is not an empty one, and every denial is exactly
the negation of the thing it denies:

```text
media.class = ""        # false: there is no media.class to be empty
media.class != "Audio"  # true:  it is certainly not "Audio"
media.class is set      # false
```

That is what makes `not` distribute the way a reader expects, and it is why
`is set` exists. A rule that means *has a class, and it is not Audio* says so:

```text
media.class is set and media.class != "Audio"
```

## Strings

Values are always quoted. Either `"` or `'` opens a string and they mean the
same thing, so a value holding one kind of quote can be written with the other
and nothing escaped:

```text
node.description = 'Bob"s microphone'
```

The escapes are `\\`, `\"`, `\'`, `\n`, `\r`, `\t`, `\0`, and `\u{7f}` for a
codepoint. Anything else after a backslash is an error rather than a literal
backslash, so a Windows-style path or a regular expression full of `\d` is
written with each backslash doubled.

A rule is always written back with double quotes, and only the characters that
have to be escaped are.

## Property names

A property is written bare when it reads as one word: a letter or `_` followed
by letters, digits, `_`, `.`, `-` or `:`. That covers every PipeWire key.
Anything else (a key with a space in it, or one spelled like a keyword) is
written in quotes, exactly like a value:

```text
"weird key" = "1"
```

## Regular expressions

Patterns are ordinary regular expressions, with two limits. The character
classes are ASCII, so `\d`, `\w` and `\s` match what they match in English and
`\p{...}` classes are unavailable. There are no backreferences and no lookaround
either.

A pattern is **unanchored**, so `port.name ~ "capture"` matches
`capture_FL`. Use `^` and `$` for a whole-value match.

```text
port.name ~ "^capture_(FL|FR)$"
```

A pattern that is not a valid expression is reported as an error, rather than
leaving a rule that quietly matches nothing.

## How a rule is written back

A saved rule is rewritten into one standard spelling, so what comes back is not
always the text that was typed:

| Typed | Written back |
| --- | --- |
| `a == "1"` | `a = "1"` |
| `not a = "1"` | `a != "1"` |
| `a is not set` | `a is unset` |
| `a is not unset` | `a is set` |
| `a = "1" && b = "2"` | `a = "1" and b = "2"` |
| `a = 'say "hi"'` | `a = "say \"hi\""` |

Redundant parentheses are dropped. The ones that change the reading stay:

```text
(a = "1" or b = "2") and c = "3"
```

## Errors

A rule that does not parse is marked underneath, at the part that is wrong:

```text
node.name ~ "(unclosed"
            ^^^^^^^^^^^ invalid regular expression: unclosed group
```

## Useful properties

PipeWire publishes far more than this, and `pw-dump` is how to see what a
particular object actually carries. The ones worth naming in a rule are usually:

| Property | On | Example |
| --- | --- | --- |
| `node.name` | node | `alsa_output.pci-0000_00_1f.3.analog-stereo` |
| `node.description` | node | `Built-in Audio Analog Stereo` |
| `node.nick` | node | `Built-in Audio` |
| `media.class` | node | `Audio/Sink`, `Stream/Output/Audio` |
| `application.name` | node | `Firefox` |
| `object.path` | node | `alsa:pcm:0:front:0:playback` |
| `device.description` | node | `Built-in Audio` |
| `port.name` | port | `playback_FL`, `capture_1` |
| `port.alias` | port | `Built-in Audio:playback_FL` |
| `port.id` | port | `0` |
| `audio.channel` | port | `FL`, `FR`, `MONO` |
| `format.dsp` | port | `32 bit float mono audio` |

## Examples

```text
# One device, both channels of it.
node.name = "alsa_output.pci-0000_00_1f.3.analog-stereo"

# Every browser stream, whichever process it belongs to this time.
application.name ~ "^(Firefox|Chromium)$" and media.class = "Stream/Output/Audio"

# The left channel of anything that has one.
audio.channel = "FL"

# A device whose ports are numbered differently between sessions. A description
# is the device's own words for itself, so it is matched by what it starts with
# rather than in full: they are long, and they gain a suffix when the profile
# changes under them.
node.description ~ "^Scarlett 2i2" and port.name ~ "^capture_[0-9]+$"

# Everything from one application except what it monitors.
application.name = "Ardour" and port.name !~ "^monitor_"
```
