#[cfg(test)]
mod browser_death {
    use crate::browser_death;

    #[test]
    fn a_dead_session_says_its_own_name() {
        let error = anyhow::anyhow!(
            "invalid session id: Tried to run command without establishing a connection"
        );

        assert_eq!(browser_death(&error), Some("invalid session id"));
    }

    #[test]
    fn the_wrapper_says_it_without_the_state_line() {
        let error = anyhow::anyhow!("The WebDriver session id is invalid: something further in")
            .context("pressing the crossing");

        assert_eq!(browser_death(&error), Some("session id is invalid"));
    }

    #[test]
    fn a_death_buried_in_the_chain_is_still_found() {
        let error = anyhow::anyhow!("session deleted because of page crash")
            .context("waiting for the strip to answer");

        assert_eq!(
            browser_death(&error),
            Some("session deleted because of page crash")
        );
    }

    #[test]
    fn a_driver_that_cannot_be_reached_is_also_a_death() {
        let error = anyhow::anyhow!("error sending request for url (http://127.0.0.1:9/session)")
            .context("finding the one element");

        assert_eq!(browser_death(&error), Some("error sending request"));
    }

    #[test]
    fn anything_else_stays_an_ordinary_failure() {
        for said in [
            "the log to be showing [\"e2e-log\"] did not agree, last read []",
            "test timed out",
            "the page threw: something a component said",
            "no such element: unable to locate the strip",
        ] {
            let error = anyhow::anyhow!("{said}");
            assert_eq!(browser_death(&error), None, "{said} is not a death");
        }
    }
}
