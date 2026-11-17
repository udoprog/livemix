//! The catalog of every message on the surface, and the phrasebook over it.

use phrasebook::{Catalog, Lang, Phrasebook, Source};

pub(crate) use api::Locale;
pub(crate) use phrasebook::{Phrases, Value, args};

static L10N: Catalog = Catalog::new(
    "livemix",
    &[Source::new(
        Lang::EN_US,
        include_str!("../locales/en-US.ftl"),
    )],
);

/// Every shipped [`Locale`], in selector order, over the one catalog. The first
/// declared language is the fallback, and [`Locale::DEFAULT`] is listed first.
pub(crate) fn phrasebook() -> Phrasebook {
    Phrasebook::builder()
        .languages(
            Locale::ALL
                .iter()
                .map(|locale| (lang(*locale), locale.label())),
        )
        .catalog(&L10N)
        .catalog(&plinth::phrasebookcatalog01::L10N)
        .build()
}

/// The handle to render with when nothing provides one: the catalog alone in
/// its default language, which phrasebook builds once per thread.
pub(crate) fn fallback() -> Phrases {
    Phrases::from_catalog(&L10N)
}

/// The conversion fails only for koine's language-less `DEFAULT`, which no
/// shipped locale is.
pub(crate) fn lang(locale: Locale) -> Lang {
    Lang::try_from(locale.koine()).unwrap_or(Lang::EN_US)
}

/// A handle open at `locale`, over a phrasebook of its own.
#[cfg(test)]
pub(crate) fn phrases(locale: Locale) -> Phrases {
    phrasebook().phrases(lang(locale))
}

/// The shipped locale a handle is open at.
pub(crate) fn locale(phrases: &Phrases) -> Locale {
    phrasebook::koine03::locale(phrases.lang())
        .and_then(Locale::shipped)
        .unwrap_or(Locale::DEFAULT)
}

/// The language to start in: a previous choice if there is one, otherwise the
/// browser's preference, otherwise the default.
pub(crate) fn initial() -> Phrases {
    phrasebook::browser::initial(&phrasebook())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use phrasebook::check;

    use super::*;

    const EN: &str = include_str!("../locales/en-US.ftl");

    fn english() -> Phrases {
        phrases(Locale::EN_US)
    }

    /// **The catalog is sound, and every language in it defines exactly the
    /// default's messages.**
    #[test]
    fn the_catalog_is_sound() {
        check::all(&L10N, &[]).unwrap();
    }

    /// **Every shipped language has a source in the catalog**, which
    /// [`check::all`] cannot see: it checks the languages the catalog has.
    #[test]
    fn every_shipped_language_has_a_source() {
        for locale in Locale::ALL {
            assert!(
                L10N.source(lang(*locale)).is_some(),
                "{locale} has no source"
            );
        }
    }

    /// **The default is the phrasebook's fallback**, which holds only while it
    /// is listed first.
    #[test]
    fn the_default_is_the_fallback() {
        assert_eq!(phrasebook().fallback(), lang(Locale::DEFAULT));
        assert_eq!(fallback().lang(), lang(Locale::DEFAULT));
    }

    /// This crate's own directory, taken at compile time rather than from the
    /// working directory: the same sweep is started from the workspace root by
    /// `tools`, and a relative `src` means two different places.
    fn web(part: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(part)
    }

    /// The sweep both directions come from, run once per test rather than
    /// shared: it reads the crate's sources in about the time an assertion
    /// takes, and a shared one would make each test's failure the other's.
    fn strings() -> sweep::Strings {
        sweep::check_l10n(&web("locales/en-US.ftl"), &web("src")).expect("a sweep of the keys")
    }

    /// **Every word `crates/api` names itself with resolves.** api is the wire
    /// contract, so its enums answer with a message key and the caller looks it
    /// up. The sweep cannot hold these: it reads this crate's sources, and the
    /// only literal spelling of each key is one crate further back, which is
    /// what the `FAMILIES` exemption there covers. So a variant added to one of
    /// these enums without a line in the catalog would read as its own key on
    /// the surface, and this is what refuses it.
    #[test]
    fn every_key_the_wire_contract_names_resolves() {
        let keys = api::PluginKind::ALL
            .iter()
            .map(|kind| kind.label())
            .chain(api::PluginKind::ALL.iter().map(|kind| kind.tag()))
            .chain(api::Insertion::ALL.iter().map(|point| point.label()))
            .chain(
                [api::Direction::Input, api::Direction::Output]
                    .iter()
                    .map(|direction| direction.long()),
            )
            .chain(api::AudioBackendKind::ALL.iter().map(|kind| kind.title()))
            .chain(api::RouteVoid::ALL.iter().map(|void| void.key()));

        check::defines(&L10N, Lang::EN_US, keys, &[]).unwrap();
    }

    /// **And every key the code asks for exists.**
    #[test]
    fn every_key_the_code_asks_for_exists() {
        let missing = strings()
            .missing
            .iter()
            .map(|(key, at)| format!("{at} asks for {key}, which is missing"))
            .collect::<Vec<_>>();

        assert!(missing.is_empty(), "{missing:?}");
    }

    /// **Both halves of the clock page's vocabulary exist.**
    #[test]
    fn both_clock_vocabularies_are_complete() {
        let l10n = english();
        let asked = sweep::asked_for(&web("src"), &["self.word(\""]).expect("a sweep of the words");

        assert!(
            !asked.is_empty(),
            "the scan found no backend-named readings, which means it stopped \
             working rather than that the clock page stopped having any",
        );

        for (key, at) in asked {
            for key in [key.clone(), format!("{key}-device")] {
                assert!(
                    l10n.try_text(&key).is_some(),
                    "{at} asks for {key}, which is missing"
                );
            }
        }
    }

    /// **And every key in the file is one something asks for**, plinth's
    /// overrides aside: plinth's components ask for those.
    #[test]
    fn every_key_is_one_something_asks_for() {
        let dangling = strings()
            .dangling
            .into_iter()
            .filter(|key| !key.starts_with("plinth-"))
            .collect::<Vec<_>>();

        assert!(dangling.is_empty(), "nothing asks for {dangling:?}");
    }

    /// **What is read on the surface is written in ASCII punctuation.**
    #[test]
    fn the_surface_is_written_in_ascii_punctuation() {
        const TYPOGRAPHIC: [(char, &str); 6] = [
            (
                '\u{2014}',
                "an em dash, which is a clause wanting a conjunction",
            ),
            ('\u{2013}', "an en dash; a range reads \"x to y\""),
            ('\u{2026}', "an ellipsis; three full stops read the same"),
            (
                '\u{201c}',
                "a curly quote; the straight one is the same quote",
            ),
            (
                '\u{201d}',
                "a curly quote; the straight one is the same quote",
            ),
            (
                '\u{00b7}',
                "a middot; a title takes a colon and a summary a comma",
            ),
        ];

        let mut found = 0;

        for line in EN.lines() {
            let Some((key, value)) = line.split_once(" = ") else {
                continue;
            };

            if key.starts_with([' ', '#', '.']) {
                continue;
            }

            found += 1;

            for (character, why) in TYPOGRAPHIC {
                assert!(
                    !value.contains(character),
                    "{key} holds {character:?}, {why}"
                );
            }
        }

        assert!(
            found > 100,
            "the scan read {found} messages, which means it stopped working \
             rather than that the application stopped having any",
        );
    }

    /// **Sends and Feeds are two nouns, and each is described in its own
    /// vocabulary** - not the one shared verb this pair used before the
    /// Sends/Feeds rename, which is exactly the muddle that rename was for.
    #[test]
    fn a_route_is_described_with_one_verb_for_its_own_direction() {
        let l10n = english();
        let args = args([("name", "X"), ("dca", "X")]);

        for key in [
            "strip-sends-name",
            "strip-sends-show",
            "strip-sends-none",
            "window-mix-sends",
            "mix-showing-sends",
        ] {
            let text = l10n.msg(key, &args).to_lowercase();

            assert!(
                text.contains("send"),
                "{key} does not describe a route as sending: {text}"
            );
        }

        for key in [
            "strip-receives-name",
            "strip-receives-show",
            "strip-receives-none",
            "window-mix-receives",
            "mix-showing-feeds",
            "strip-link-hint",
            "strip-unlink-hint",
        ] {
            let text = l10n.msg(key, &args).to_lowercase();

            assert!(
                text.contains("feed") || text.contains("fed"),
                "{key} does not describe a route as feeding: {text}"
            );
        }
    }

    /// **A `-detail` is the rest of a line, and the line has to be there.**
    #[test]
    fn every_detail_has_the_line_it_explains() {
        let details = check::ids(&L10N, Lang::EN_US)
            .into_iter()
            .filter(|key| key.ends_with("-detail"))
            .collect::<Vec<_>>();

        assert!(
            details.len() > 15,
            "the scan found {} details, which means the naming changed rather \
             than that the application stopped explaining anything",
            details.len(),
        );

        let lines = details
            .iter()
            .map(|detail| detail.trim_end_matches("-detail"));

        check::defines(&L10N, Lang::EN_US, lines, &[]).unwrap();
    }

    #[test]
    fn placeables_are_interpolated() {
        let l10n = english();
        let text = l10n.msg("toolbar-dsp-glitches", &args([("count", 3)]));
        assert!(text.contains('3'), "{text}");
    }

    /// **One orphaned mapping is not "1 mappings".**
    #[test]
    fn orphaned_mappings_are_counted_in_the_right_number() {
        let l10n = english();

        let say = |count: usize| l10n.msg("midi-orphaned", &args([("count", count)]));

        let one = say(1);
        assert!(one.starts_with("One mapping "), "{one}");

        let two = say(2);
        assert!(two.contains("2") && two.contains("mappings"), "{two}");
    }

    /// **A controller with no mappings has none to warn about.**
    #[test]
    fn controller_removal_cost_mentions_mappings_only_when_some_exist() {
        let l10n = english();

        let say = |count: usize| l10n.msg("controllers-remove-cost", &args([("mappings", count)]));

        let none = say(0);
        assert!(!none.contains("mapping"), "{none}");

        let some = say(3);
        assert!(some.contains('3') && some.contains("mappings"), "{some}");
    }

    /// **A count picks the same words whether it came as a number or as its
    /// digits.**
    #[test]
    fn a_selected_count_reads_the_same_as_digits() {
        let l10n = english();

        for (key, names) in [
            ("session-people", &["count"][..]),
            ("project-summary", &["tracks", "takes"]),
        ] {
            for n in [0u32, 1, 2, 12] {
                let number = args(names.iter().map(|name| (*name, Value::from(n))));
                let digits = args(names.iter().map(|name| (*name, Value::from(n.to_string()))));

                assert_eq!(
                    l10n.msg(key, &digits),
                    l10n.msg(key, &number),
                    "{key} with {n} as digits"
                );
            }
        }
    }

    /// **Only a selected variable is read as a number.**
    #[test]
    fn digits_that_are_not_selected_on_stay_as_written() {
        let l10n = english();

        let text = l10n.msg(
            "tracks-editor-notes-picked",
            &args([("picked", "01"), ("count", "1e3")]),
        );

        assert_eq!(text, "01 of 1e3 selected");
    }

    /// **A browser preferring a regional variant gets its language.**
    #[test]
    fn a_preference_matches_on_the_primary_subtag() {
        let book = phrasebook();
        assert_eq!(book.negotiate(["en-GB"]), lang(Locale::EN_US));
        assert_eq!(book.negotiate(["en"]), lang(Locale::EN_US));
        assert_eq!(book.negotiate(["xx"]), lang(Locale::DEFAULT));
        assert_eq!(Locale::from_code("en-US"), Some(Locale::EN_US));
        assert_eq!(Locale::from_code("nope"), None);
        assert_eq!(locale(&english()), Locale::EN_US);
    }

    /// **A locale livemix has no flag for draws the UN flag**, rather than an
    /// `<flag>` with nothing behind it. Sync follows the language-to-country
    /// mapping, so an unmapped regional country can remain unvendored even
    /// after a refresh. Shipped locales must not silently rely on that fallback.
    /// Missing flag backgrounds are otherwise silent, so both cases are pinned.
    #[test]
    fn an_unvendored_flag_falls_back_to_the_united_nations() {
        assert_eq!(Locale::EN_US.flag(), "US");

        for locale in Locale::ALL {
            assert_ne!(
                locale.flag(),
                Locale::UNKNOWN_FLAG,
                "{locale} is shipped and its flag is not vendored"
            );
        }

        let unvendored = Locale::from_iso("eng-AQ").expect("a locale with no vendored flag");
        assert_eq!(unvendored.flag(), Locale::UNKNOWN_FLAG);

        let unmapped = Locale::from_iso("aaa").expect("a language with no country of its own");
        assert_eq!(unmapped.flag(), Locale::UNKNOWN_FLAG);
    }
}
