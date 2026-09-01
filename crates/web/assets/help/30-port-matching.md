id: port-matching
title: Port matching
kind: reference
version: 0.0.0

A wire from a channel to a microphone is not really a wire to that
microphone - it is a wire to whatever answers to a description. That
matters because the thing on the other end keeps changing identity: an
interface unplugged and plugged back in is a new device as far as the
system is concerned, and a restarted application is a new one too. The only
part of it that stays the same is what it says about itself - its name, what
kind of thing it is, and so on. PipeWire calls those **properties**, and a
**rule** is how livemix is told which properties to look for:

```text
node.name = "Firefox" and port.name ~ "^output_"
```

A rule is checked against the properties of a port **and** of the node that
owns it, together, so one rule can name both the application and the exact
channel of it you want.

## See the properties for yourself

Everything below is written against a made-up machine that only exists on
this page: a built-in output, an audio interface, and two applications
playing through it. Open one to see the properties it announces itself
with - that is where every name used in a rule comes from.

```livemix
inspector
```

## Reading the first example

Take the rule from the top of this page apart: `node.name = "Firefox"` is
true for a node whose name is exactly `Firefox`, and `port.name ~
"^output_"` is true for a port whose name *contains* `output_` at the
start. `and` joins them, so the whole thing reads as "Firefox, and one of
its ports starting with output_".

| Written | Matches when |
| --- | --- |
| `key = "value"` | the property is present and is exactly `value` |
| `key != "value"` | it is not, including when the property is absent |
| `key ~ "pattern"` | the property is present and the pattern is found in it |
| `key !~ "pattern"` | it is not, including when the property is absent |
| `key is set` | the property is present, whatever it says |
| `key is unset` | the property is absent |

`==` is accepted for `=`, and `is not set` for `is unset`. They are the same
comparison, and a saved rule is always written back in the first spelling.

## Try writing one

**Add** a rule to a channel below, write it, and watch what it matches on
each keystroke. Nothing here touches the mixer actually running on this
machine.

```livemix
rules
```

## Combining more than one comparison

`and`, `or` and `not` work the way they do everywhere else, with `not`
binding tightest, then `and`, then `or`. Parentheses group:

```text
node.name = "Firefox" and (port.name = "output_FL" or port.name = "output_FR")
```

`&&`, `||` and `!` are accepted as `and`, `or` and `not`, and keywords may be
written in any case (`AND` reads the same as `and`). A property that happens
to be spelled like one of these words is written in quotes instead:
`"is" = "1"`.

Two constants round this out: `true` matches everything and `false` matches
nothing, which lets a rule say either without inventing a placeholder
comparison. An empty rule is not the same as `false` - text with nothing in
it does not parse at all, since a link with nothing said about it would
otherwise match the entire graph.

## When a property simply is not there

A property that is missing is not the same as one that is empty, and every
negative comparison is exactly the opposite of the positive one it denies:

```text
media.class = ""        # false: there is no media.class to be empty
media.class != "Audio"  # true:  it is certainly not "Audio"
media.class is set      # false
```

That is also why `is set` exists: a rule that means "has a class, and it is
not Audio" has to say both halves, or the absent case slips through:

```text
media.class is set and media.class != "Audio"
```

## Writing text and names precisely

A value is always quoted, with either `"` or `'` - both mean the same thing,
so a value holding one kind of quote can be written with the other and
nothing needs escaping:

```text
node.description = 'Bob"s microphone'
```

Where escaping is unavoidable, the choices are `\\`, `\"`, `\'`, `\n`, `\r`,
`\t`, `\0`, and `\u{7f}` for a codepoint - anything else after a backslash is
an error, so a Windows-style path or a regular expression full of `\d` needs
every backslash doubled. A saved rule is always written back with double
quotes, escaping only what has to be.

A property name can be written bare - a letter or `_`, followed by letters,
digits, `_`, `.`, `-` or `:` - which covers every PipeWire key there is.
Anything else, such as a name with a space in it, is written in quotes just
like a value: `"weird key" = "1"`.

Patterns are ordinary regular expressions, with two limits worth knowing:
character classes are ASCII only, so `\d`, `\w` and `\s` match what they
match in English and `\p{...}` is unavailable, and there are no
backreferences or lookaround. A pattern is also **unanchored** by default -
`port.name ~ "capture"` matches `capture_FL` - so use `^` and `$` for a
whole-value match:

```text
port.name ~ "^capture_(FL|FR)$"
```

A pattern that fails to parse is reported as an error rather than silently
matching nothing.

## Where the answer shows up

A rule is not a setting sitting somewhere on its own - it *is* a link on the
matrix, made the moment something it names appears and taken down the moment
that thing goes. Below is the same made-up machine again, this time wired
to livemix's own inputs, since a rule naming Firefox is really a rule about
something feeding livemix.

Each device is a row, and the ticks along it are the links themselves. A
rule makes exactly those same ticks, with nobody having to press them.

Both sides of the matrix can be collapsed or opened. A device is one row
until it is opened into the ports it publishes, and a livemix strip is one
column until it is opened into its own channels - press the name at the
head of either to open it. A tick between two collapsed things wires them
the obvious way: a stereo device into a stereo strip puts FL on the left and
FR on the right, and either side left collapsed reaches the whole of the
other. Open a side when you need to be exact about which channel goes
where.

```livemix
routing
```

A **question mark** is worth knowing about: it is a third answer, meaning
something *other than livemix* wired that pairing - a patchbay, `pw-link`,
or the desktop putting a device back where it was. The signal really is
travelling, but livemix will not bring it back once that device disappears,
because nothing here ever asked for it. Press the question mark to write
the rule that does, and from then on the link is livemix's own and returns
by itself.

## Where a rule actually lives

There is one rule per link, and a link is one channel of one livemix port -
so a stereo port carries two separate sets of rules, exactly as its two
sides are two separate ports everywhere else. A press on a collapsed column
writes one rule on each side at once; opening the column back out is how
they are read back and edited individually.

Rules are written in the **rules window**, reached from the button in a
links window's titlebar. Each one is a single line of text, with the error
shown underneath if it fails to parse, and the ports it currently matches
shown under that, re-checked on every keystroke. A rule that lists nothing
is not necessarily wrong - naming a device that happens to be unplugged
right now is the whole point of writing one - but an empty match list is
also the fastest way to notice a typo.

A rule can be switched off without being deleted. Removing it outright takes
every link it made down with it.

The matrix itself still ticks one cell at a time: a press on an empty cell
writes the rule that names exactly that one port, and a press on a cell it
already wrote takes that rule away again. A cell reached by a *broader*
rule - one naming more than just that port - is drawn differently and does
not un-tick on a press, since narrowing or deleting somebody's wider rule is
not something a single checkbox should quietly do. Pressing it opens the
rules window instead, so the whole rule can be seen and changed on purpose.

## What the matrix leaves out

Only two kinds of port are missing from it. livemix's own ports are left
out, since those are the strips being patched rather than something to
patch them to. And ports carrying something a desk cannot use at all: a
PipeWire graph also holds video and plain control ports, and those do not
appear either.

**MIDI is included**, since a keyboard or a control surface is exactly what
this matrix exists to find. Every other audio or MIDI port appears, with
all of its properties, whether or not they look useful for anything.

## How a saved rule is written back

A saved rule is rewritten into one standard spelling, so what comes back
later is not always the exact text that was typed:

| Typed | Written back |
| --- | --- |
| `a == "1"` | `a = "1"` |
| `not a = "1"` | `a != "1"` |
| `a is not set` | `a is unset` |
| `a is not unset` | `a is set` |
| `a = "1" && b = "2"` | `a = "1" and b = "2"` |
| `a = 'say "hi"'` | `a = "say \"hi\""` |

Parentheses that do not change the reading are dropped. The ones that do
stay:

```text
(a = "1" or b = "2") and c = "3"
```

## Errors

A rule that fails to parse is marked underneath, right at the part that is
wrong:

```text
node.name ~ "(unclosed"
            ^^^^^^^^^^^ invalid regular expression: unclosed group
```

## Properties worth knowing

PipeWire publishes far more than this, and `pw-dump` is how to see
everything a particular object actually carries. The ones worth reaching
for in an ordinary rule are usually:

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
