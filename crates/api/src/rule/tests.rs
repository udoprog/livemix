use super::{ParseRuleError, Rule, RuleErrorKind, Span};

/// Parse, or panic with the error so a failing case says what it was.
#[track_caller]
fn parse(input: &str) -> Rule {
    match Rule::parse(input) {
        Ok(rule) => rule,
        Err(error) => panic!("{input:?}: {error} at {}", error.span()),
    }
}

#[track_caller]
fn error(input: &str) -> ParseRuleError {
    match Rule::parse(input) {
        Ok(rule) => panic!("{input:?}: expected an error, parsed {rule}"),
        Err(error) => error,
    }
}

/// Everything a rule can say, written the way it is canonically written back.
///
/// A rule that survives being written out and read back is the whole contract
/// between the stored tree and the language, so the corpus is checked both ways
/// by [`the_language_and_the_tree_are_inverses`].
const CANONICAL: &[&str] = &[
    r#"true"#,
    r#"false"#,
    r#"not true"#,
    r#"node.name = "TEST""#,
    r#"node.name != "TEST""#,
    r#"node.name ~ "^alsa_""#,
    r#"node.name !~ "^alsa_""#,
    r#"node.name is set"#,
    r#"node.name is unset"#,
    r#"a = "1" and b = "2" and c = "3""#,
    r#"a = "1" or b = "2" or c = "3""#,
    r#"a = "1" or b = "2" and c = "3""#,
    r#"(a = "1" or b = "2") and c = "3""#,
    r#"not (a = "1" and b = "2")"#,
    r#"not (a = "1" or b = "2")"#,
    r#"(node.name = "TEST" and port.name = "TOOT") or node.name is unset"#,
    r#""a property with spaces" = "1""#,
    r#""is" = "1""#,
    r#"a = "quote \" backslash \\ newline \n tab \t""#,
];

#[test]
fn the_language_and_the_tree_are_inverses() {
    for input in CANONICAL {
        let rule = parse(input);
        let written = rule.to_string();

        // Writing a parsed rule out and reading it back is the identity, and
        // what is written is what a user would have typed.
        assert_eq!(parse(&written), rule, "{input:?}");

        // Everything but the one case that is bracketed for the reader's sake
        // is already canonical.
        if *input != r#"(node.name = "TEST" and port.name = "TOOT") or node.name is unset"# {
            assert_eq!(written, *input);
        }
    }
}

#[test]
fn parentheses_only_survive_where_they_change_the_reading() {
    // `and` binds tighter than `or`, so the brackets in the docs' own example
    // are the ones a reader puts in and the language does not need.
    let rule = parse(r#"(node.name = "TEST" and port.name = "TOOT") or node.name is unset"#);

    assert_eq!(
        rule.to_string(),
        r#"node.name = "TEST" and port.name = "TOOT" or node.name is unset"#
    );

    assert_eq!(
        rule,
        Rule::any([
            Rule::all([
                Rule::equals("node.name", "TEST"),
                Rule::equals("port.name", "TOOT"),
            ]),
            Rule::unset("node.name"),
        ])
    );

    // Where they do change it, they are put back.
    let rule = parse(r#"(a = "1" or b = "2") and c = "3""#);
    assert_eq!(rule.to_string(), r#"(a = "1" or b = "2") and c = "3""#);
}

#[test]
fn one_expression_has_one_tree_however_it_is_written() {
    // Spellings that differ only in how they are typed land on the same tree, so
    // nothing downstream has to know which of them was used.
    for (left, right) in [
        (r#"a = "1""#, r#"a == "1""#),
        (r#"a = "1" and b = "2""#, r#"a = "1" && b = "2""#),
        (r#"a = "1" or b = "2""#, r#"a = "1" || b = "2""#),
        (r#"a = "1" and b = "2""#, r#"a = "1" AND b = "2""#),
        (r#"not a = "1""#, r#"a != "1""#),
        (r#"not a = "1""#, r#"!a = "1""#),
        (r#"a is unset"#, r#"a is not set"#),
        (r#"a is set"#, r#"a is not unset"#),
        (r#"a is set"#, r#"not a is unset"#),
        (
            r#"a = "1" and b = "2" and c = "3""#,
            r#"(a = "1" and b = "2") and c = "3""#,
        ),
        (
            r#"a = "1" and b = "2" and c = "3""#,
            r#"a = "1" and (b = "2" and c = "3")"#,
        ),
        (
            r#"a = "1" or b = "2" or c = "3""#,
            r#"(a = "1" or b = "2") or c = "3""#,
        ),
        (r#"a = "1""#, r#"(((a = "1")))"#),
        (r#"a = "1""#, r#""a" = "1""#),
    ] {
        assert_eq!(parse(left), parse(right), "{left:?} and {right:?}");
    }
}

#[test]
fn a_group_of_one_is_that_rule_and_an_empty_group_is_a_constant() {
    let one = Rule::equals("a", "1");

    assert_eq!(Rule::all([one.clone()]), one);
    assert_eq!(Rule::any([one.clone()]), one);

    assert_eq!(Rule::all([]), Rule::always());
    assert_eq!(Rule::any([]), Rule::never());

    assert_eq!(Rule::always().to_string(), "true");
    assert_eq!(Rule::never().to_string(), "false");

    assert_eq!(parse("true"), Rule::always());
    assert_eq!(parse("false"), Rule::never());

    // `true` is the identity of `and` and `false` of `or`, so a group holding
    // one is the group without it.
    assert_eq!(Rule::all([Rule::always(), one.clone()]), one);
    assert_eq!(Rule::any([Rule::never(), one.clone()]), one);
}

#[test]
fn several_expressions_join_into_one_rule() {
    // What a surface offering a box per expression does with them.
    let lines = [r#"node.name = "TEST""#, r#"port.name ~ "^capture_""#];

    let rule = Rule::all(lines.iter().map(|line| parse(line)));

    assert_eq!(
        rule.to_string(),
        r#"node.name = "TEST" and port.name ~ "^capture_""#
    );
}

/// Narrowing a rule by one more condition, which is how a surface offering a
/// button beside a property does it: build the tree and write it out, never
/// append ` and …` to the text.
///
/// Everything that makes the text right falls out of that — quoting a value with
/// a quote in it, bracketing a disjunction so the new condition does not bind to
/// its last branch alone, keeping a run of `and` flat however many times the
/// button is pressed. An append has to get each of those right separately, and
/// gets the second one wrong on the very first press.
#[test]
fn a_rule_is_narrowed_by_building_it_rather_than_by_appending_to_it() {
    let narrow = |text: &str, key: &str, value: &str| {
        Rule::all([parse(text), Rule::equals(key, value)]).to_string()
    };

    assert_eq!(
        narrow(r#"node.name = "x""#, "port.name", "capture_FL"),
        r#"node.name = "x" and port.name = "capture_FL""#
    );

    // The one an append gets wrong: without the brackets this reads as
    // `a or (b and c)`, which still matches everything `a` did.
    assert_eq!(
        narrow(r#"a = "1" or b = "2""#, "c", "3"),
        r#"(a = "1" or b = "2") and c = "3""#
    );

    // A run of conditions stays one flat conjunction, however many are added.
    let once = narrow(r#"a = "1""#, "b", "2");
    assert_eq!(
        narrow(&once, "c", "3"),
        r#"a = "1" and b = "2" and c = "3""#
    );

    // Narrowing what matched everything leaves the condition standing alone,
    // since that is what `true and x` is.
    assert_eq!(narrow("true", "a", "1"), r#"a = "1""#);

    // And a value is quoted by the writer, whatever is in it.
    assert_eq!(
        narrow("true", "node.description", "Bob's \"Mic\""),
        "node.description = \"Bob's \\\"Mic\\\"\""
    );
}

#[test]
fn strings_carry_what_was_escaped_into_them() {
    let rule = parse(r#"a = "quote \" slash \\ nl \n cr \r tab \t nul \0 u \u{41}""#);

    assert_eq!(
        rule,
        Rule::equals("a", "quote \" slash \\ nl \n cr \r tab \t nul \0 u A")
    );

    // Either quote opens a string, so a value holding one of them can be
    // written without escaping anything. What is written back is always double
    // quoted.
    let rule = parse(r#"a = 'say "hi"'"#);

    assert_eq!(rule, Rule::equals("a", "say \"hi\""));
    assert_eq!(rule.to_string(), r#"a = "say \"hi\"""#);

    // A control character is written as its codepoint rather than as itself.
    let rule = Rule::equals("a", "bell \u{7} and delete \u{7f}");

    assert_eq!(rule.to_string(), r#"a = "bell \u{7} and delete \u{7f}""#);
    assert_eq!(parse(&rule.to_string()), rule);

    // Non-ASCII is text, not something to escape.
    let rule = Rule::equals("a", "Ünïcödé");

    assert_eq!(rule.to_string(), r#"a = "Ünïcödé""#);
    assert_eq!(parse(&rule.to_string()), rule);
}

#[test]
fn a_property_is_quoted_when_it_has_to_be() {
    for (property, written) in [
        ("node.name", r#"node.name = "1""#),
        ("port.dsp:name", r#"port.dsp:name = "1""#),
        ("text-color", r#"text-color = "1""#),
        ("_private", r#"_private = "1""#),
        // Reserved words, and anything the lexer would not read as one word.
        ("is", r#""is" = "1""#),
        ("AND", r#""AND" = "1""#),
        ("two words", r#""two words" = "1""#),
        ("1st", r#""1st" = "1""#),
        ("", r#""" = "1""#),
    ] {
        let rule = Rule::equals(property, "1");

        assert_eq!(rule.to_string(), written);
        assert_eq!(parse(written), rule);
    }
}

#[test]
fn a_rule_answers_for_the_properties_of_one_object() {
    let firefox = [
        ("node.name", "Firefox"),
        ("port.name", "output_FL"),
        ("media.class", "Stream/Output/Audio"),
    ];

    for (input, expected) in [
        (r#"node.name = "Firefox""#, true),
        (r#"node.name = "firefox""#, false),
        (r#"node.name != "Chrome""#, true),
        (r#"port.name ~ "^output_""#, true),
        (r#"port.name ~ "^input_""#, false),
        (r#"port.name !~ "^input_""#, true),
        (r#"node.name is set"#, true),
        (r#"node.name is unset"#, false),
        (r#"node.name = "Firefox" and port.name = "output_FL""#, true),
        (
            r#"node.name = "Firefox" and port.name = "output_FR""#,
            false,
        ),
        (r#"node.name = "Chrome" or port.name = "output_FL""#, true),
        (r#"true"#, true),
        (r#"false"#, false),
        // An absent property is not an empty one, and a negation is exactly the
        // negation: neither comparison holds, so both denials do.
        (r#"object.path = """#, false),
        (r#"object.path is set"#, false),
        (r#"object.path != "anything""#, true),
        (r#"object.path !~ ".""#, true),
        (r#"object.path is unset"#, true),
    ] {
        assert_eq!(parse(input).is_match(&firefox), expected, "{input:?}");
    }
}

#[test]
fn a_rule_reads_properties_out_of_the_maps_a_caller_holds() {
    use std::collections::{BTreeMap, HashMap};

    let rule = parse(r#"node.name = "Firefox""#);

    let map = HashMap::from([("node.name".to_owned(), "Firefox".to_owned())]);
    assert!(rule.is_match(&map));

    let map = BTreeMap::from([("node.name".to_owned(), "Firefox".to_owned())]);
    assert!(rule.is_match(&map));

    let pairs = vec![("node.name", "Firefox")];
    assert!(rule.is_match(&pairs));

    assert!(rule.is_match(&&pairs));
}

#[test]
fn the_stored_form_is_the_tree_written_as_json() {
    let rule = parse(r#"node.name = "TEST" and port.name !~ "^monitor_""#);

    assert_eq!(
        rule.to_json().unwrap(),
        concat!(
            r#"{"type":"all","rules":["#,
            r#"{"type":"eq","property":"node.name","value":"TEST"},"#,
            r#"{"type":"not","rule":{"type":"match","property":"port.name","pattern":"^monitor_"}}"#,
            r#"]}"#,
        )
    );

    // An empty group is the tag alone, and reads back as the constant it is.
    assert_eq!(Rule::always().to_json().unwrap(), r#"{"type":"all"}"#);
    assert_eq!(Rule::never().to_json().unwrap(), r#"{"type":"any"}"#);

    for input in CANONICAL {
        let rule = parse(input);
        let json = rule.to_json().unwrap();

        assert_eq!(Rule::from_json(&json).unwrap(), rule, "{input:?}");
    }
}

#[test]
fn a_stored_tree_is_normalized_on_the_way_in() {
    // Nothing this module writes looks like this, but a column holds whatever
    // was written to it, and a group of one is the rule it holds.
    let json = concat!(
        r#"{"type":"all","rules":[{"type":"all","rules":["#,
        r#"{"type":"eq","property":"a","value":"1"}]}]}"#,
    );

    let rule = Rule::from_json(json).unwrap();

    assert_eq!(rule, Rule::equals("a", "1"));
    assert_eq!(rule.to_string(), r#"a = "1""#);

    // Double negation is a spelling, so it does not survive either.
    let json = concat!(
        r#"{"type":"not","rule":{"type":"not","rule":"#,
        r#"{"type":"set","property":"a"}}}"#,
    );

    assert_eq!(Rule::from_json(json).unwrap(), Rule::set("a"));
}

#[test]
fn a_stored_rule_that_cannot_be_read_is_an_error_rather_than_a_rule_that_matches() {
    // A pattern is compiled as it is decoded, so a column holding a regular
    // expression this build cannot compile fails the load rather than quietly
    // becoming a rule that matches nothing.
    let json = r#"{"type":"match","property":"a","pattern":"["}"#;
    assert!(Rule::from_json(json).is_err());

    // A rule of a kind this build does not know is not a rule.
    let json = r#"{"type":"unknown","property":"a"}"#;
    assert!(Rule::from_json(json).is_err());
}

#[test]
fn an_error_names_the_text_it_is_about() {
    // Each case in its own scope: the helper and the error it answers with want
    // the same name, and a `let` would take it from the next case.
    {
        let input = r#"a ~ "[""#;
        let found = error(input);

        assert_eq!(found.span(), Span::new(4, 7));
        assert_eq!(found.span().text(input), Some(r#""[""#));
        assert!(matches!(found.kind(), RuleErrorKind::InvalidPattern(_)));
    }

    {
        let input = r#"a = "unterminated"#;
        let found = error(input);

        assert_eq!(found.kind(), &RuleErrorKind::UnterminatedString);
        assert_eq!(found.span(), Span::new(4, input.len()));
    }

    let input = r#"a = "\q""#;
    let error = error(input);

    assert_eq!(error.kind(), &RuleErrorKind::UnknownEscape('q'));
    assert_eq!(error.span().text(input), Some(r#"\q"#));
}

#[test]
fn every_way_a_rule_can_be_unfinished_points_at_where_it_stopped() {
    for (input, span, kind) in [
        ("", Span::at(0), RuleErrorKind::ExpectedRule),
        ("   ", Span::at(3), RuleErrorKind::ExpectedRule),
        ("and", Span::new(0, 3), RuleErrorKind::ExpectedRule),
        (r#"a = "1" and"#, Span::at(11), RuleErrorKind::ExpectedRule),
        ("node.name", Span::at(9), RuleErrorKind::ExpectedOperator),
        (
            r#"node.name "TEST""#,
            Span::new(10, 16),
            RuleErrorKind::ExpectedOperator,
        ),
        ("node.name = ", Span::at(12), RuleErrorKind::ExpectedString),
        (r#"a = b"#, Span::new(4, 5), RuleErrorKind::ExpectedString),
        ("a is", Span::at(4), RuleErrorKind::ExpectedPresence),
        (
            r#"a is "x""#,
            Span::new(5, 8),
            RuleErrorKind::ExpectedPresence,
        ),
        (
            r#"(a = "1""#,
            Span::at(8),
            RuleErrorKind::ExpectedClosingParen,
        ),
        (
            r#"a = "1" b = "2""#,
            Span::new(8, 9),
            RuleErrorKind::TrailingInput,
        ),
        (
            r#"a = "1" & b = "2""#,
            Span::new(8, 9),
            RuleErrorKind::IncompleteOperator('&'),
        ),
        (
            r#"a = "1" # b"#,
            Span::new(8, 9),
            RuleErrorKind::UnexpectedCharacter('#'),
        ),
        (
            r#"a = "\u{}""#,
            Span::new(5, 8),
            RuleErrorKind::InvalidUnicodeEscape,
        ),
        (
            r#"a = "\u{d800}""#,
            Span::new(5, 13),
            RuleErrorKind::InvalidUnicodeEscape,
        ),
    ] {
        let error = error(input);

        assert_eq!(error.kind(), &kind, "{input:?}");
        assert_eq!(error.span(), span, "{input:?}");
    }
}
