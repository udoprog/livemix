use core::fmt;
use core::str::FromStr;

#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::VNode;

/// A country identified by its 2-letter ISO 3166-1 alpha-2 code, stored as four
/// bytes: the two ASCII letters followed by `0` padding.
///
/// The all-zero value is [`Country::DEFAULT`], an "unset" sentinel that is never
/// a real country. The in-memory representation is the code's bytes directly.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Country([u8; 4]);

/// Error produced when a string cannot be parsed as a [`Country`].
#[derive(Debug)]
pub struct ParseCountryErr;

impl fmt::Display for ParseCountryErr {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid country code")
    }
}

impl core::error::Error for ParseCountryErr {}

impl Country {
    /// The "unset" sentinel, never a real country.
    pub const DEFAULT: Country = Country([0; 4]);

    /// United States (`US`).
    pub const US: Country = Country::new(b"US");

    /// Build a country from its raw representation.
    ///
    /// If the input is not a valid ISO 3166-1 alpha-2 code, returns
    /// [`Country::DEFAULT`].
    ///
    /// ```
    /// use api::Country;
    ///
    /// assert_eq!(Country::new(b"US"), Country::US);
    /// assert_eq!(Country::new(b"us"), Country::US);
    /// assert_eq!(Country::new(b"ZZ"), Country::DEFAULT);
    /// ```
    #[inline]
    pub const fn new(bytes: &[u8]) -> Self {
        if bytes.len() > 4 {
            return Self::DEFAULT;
        }

        let mut out = [0u8; 4];
        let mut n = 0;

        while n < bytes.len() {
            out[n] = bytes[n].to_ascii_uppercase();
            n += 1;
        }

        let mut test = out.as_slice();

        while !test.is_empty() {
            test = match test {
                [prefix @ .., 0] => prefix,
                _ => break,
            };
        }

        if !iso3166::is_valid_alpha2(test) {
            return Self::DEFAULT;
        }

        Self(out)
    }

    /// Get the raw byte-wise representation.
    #[inline]
    pub const fn to_raw(&self) -> [u8; 4] {
        self.0
    }

    /// The ascii string corresponding to this country code.
    #[inline]
    pub fn as_str(&self) -> &str {
        if self.is_default() {
            return "default";
        }

        self.as_raw_code()
    }

    #[inline]
    fn as_raw_code(&self) -> &str {
        let end = self.0.iter().position(|&b| b == 0).unwrap_or(self.0.len());

        // SAFETY: The country code is valid through construction.
        unsafe { str::from_utf8_unchecked(&self.0[..end]) }
    }

    /// Build from a 2-letter ISO 3166-1 alpha-2 code (case-insensitive). An empty
    /// string maps to [`Country::DEFAULT`].
    pub fn from_iso(code: &str) -> Option<Self> {
        let code = code.trim();

        if code.is_empty() {
            return Some(Self::DEFAULT);
        }

        let mut bytes = [0u8; 4];
        let upper = to_upper(&mut bytes, code)?;

        let bytes = match upper.len() {
            2 if iso3166::is_valid_alpha2(upper.as_bytes()) => {
                let &[a, b] = upper.as_bytes() else {
                    return None;
                };

                [a, b, 0, 0]
            }
            _ => return None,
        };

        Some(Self(bytes))
    }

    /// Whether this is the [`Country::DEFAULT`] sentinel.
    #[inline]
    pub const fn is_default(self) -> bool {
        matches!(self.0, [0, 0, 0, 0])
    }

    /// Get a reference to a static [`iso3166::Country`], or `None` for
    /// [`Country::DEFAULT`].
    #[inline]
    pub fn to_iso(&self) -> Option<&'static iso3166::Country> {
        if self.is_default() {
            return None;
        }

        iso3166::by_alpha2(self.as_raw_code())
    }
}

impl fmt::Display for Country {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Country {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Country({self})")
    }
}

impl FromStr for Country {
    type Err = ParseCountryErr;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_iso(s).ok_or(ParseCountryErr)
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<VNode> for Country {
    #[inline]
    fn into_prop_value(self) -> VNode {
        self.to_string().into()
    }
}

fn to_upper<'a>(buf: &'a mut [u8; 4], input: &str) -> Option<&'a str> {
    let bytes = input.as_bytes();

    if bytes.len() > buf.len() {
        return None;
    }

    for (b, o) in bytes.iter().zip(buf.iter_mut()) {
        if !b.is_ascii_alphabetic() {
            return None;
        }

        *o = b.to_ascii_uppercase();
    }

    Some(unsafe { str::from_utf8_unchecked(&buf[..bytes.len()]) })
}
