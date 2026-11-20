//! The toolbar's language picker, which lists what livemix ships by its own
//! name.

use e2e::prelude::*;

/// The flag button that opens the picker.
const PICKER: &str = ".livemix-lang-select";

/// **The picker lists the locales livemix ships, under their own names.** The
/// labels are endonyms, so the one thing the picker says reads the same in
/// every language the rest of the desk can be switched to.
#[tracing::instrument(skip_all)]
pub async fn the_language_picker_lists_the_locales_livemix_ships(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(PICKER).await?.click().await?;

    driver
        .wait_until("the picker to list its locales", async || {
            let listed = driver.find_all_texts(".sockel-menu-item").await?;
            Ok(listed.iter().any(|text| text.contains("English")))
        })
        .await?;

    driver.snapshot("language-picker").await?;

    Ok(())
}
