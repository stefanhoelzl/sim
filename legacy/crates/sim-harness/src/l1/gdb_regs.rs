//! GDB register numbers by name, from the target description (`target.xml` and the documents it includes).
//!
//! The numbers differ between QEMU versions and CPU models (the FP and system registers are optional
//! features), so the adapter looks them up instead of hard-coding them.

use std::collections::BTreeMap;

use super::oracle::OracleError;
use super::rsp::Rsp;

/// The registers of a target description: name to GDB register number.
#[derive(Debug)]
pub(crate) struct RegNumbers(BTreeMap<String, u32>);

impl RegNumbers {
    /// Reads `target.xml` with its `xi:include` documents.
    ///
    /// # Errors
    /// Like [`Rsp::read_features`].
    pub(super) fn read(rsp: &mut Rsp) -> Result<Self, OracleError> {
        let mut doc = rsp.read_features("target.xml")?;
        let hrefs: Vec<String> = doc
            .split("href=\"")
            .skip(1)
            .filter_map(|part| part.split('"').next())
            .map(str::to_string)
            .collect();
        for href in hrefs {
            let included = rsp.read_features(&href)?;
            doc = doc.replace(&format!("<xi:include href=\"{href}\"/>"), &included);
        }
        Ok(Self::parse(&doc))
    }

    /// Numbers the `<reg>` elements in document order: the `regnum` attribute if present, else the
    /// previous number plus one (GDB's rule).
    pub(super) fn parse(xml: &str) -> Self {
        let mut numbers = BTreeMap::new();
        let mut next = 0u32;
        for element in xml.split("<reg").skip(1) {
            let tag = element.split('>').next().unwrap_or_default();
            let Some(name) = attr(tag, "name") else {
                continue;
            };
            let number = attr(tag, "regnum")
                .and_then(|n| n.parse().ok())
                .unwrap_or(next);
            numbers.insert(name.to_string(), number);
            next = number.saturating_add(1);
        }
        Self(numbers)
    }

    /// The number of register `name`.
    ///
    /// # Errors
    /// [`OracleError::Protocol`] if the target has no such register.
    pub(super) fn get(&self, name: &str) -> Result<u32, OracleError> {
        self.0
            .get(name)
            .copied()
            .ok_or_else(|| OracleError::Protocol(format!("target has no register {name}")))
    }
}

/// The value of attribute `key` in the text of one element.
fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(&format!(" {key}=\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

#[cfg(test)]
mod tests {
    use super::super::rsp::fake::{Stub, frame};
    use super::*;

    const CORE: &str = r#"<?xml version="1.0"?><feature name="core">
  <reg name="r0" bitsize="32"/>
  <reg name="r1" bitsize="32"/>
  <reg name="xpsr" bitsize="32" regnum="25"/>
</feature>"#;
    const VFP: &str = r#"<feature name="vfp"><reg name="d0" bitsize="64" type="float"/>
<reg name="fpscr" bitsize="32"/></feature>"#;

    #[test]
    fn numbers_follow_regnum_then_count_up() {
        let regs = RegNumbers::parse(&format!(
            "{CORE}{VFP}<reg regnum=\"9\"/><reg name=\"msp\" regnum=\"43\"/>"
        ));
        let numbers: Vec<_> = ["r0", "r1", "xpsr", "d0", "fpscr", "msp"]
            .iter()
            .map(|n| regs.get(n).unwrap())
            .collect();
        assert_eq!(numbers, [0, 1, 25, 26, 27, 43]);
        let err = regs.get("nope").unwrap_err();
        assert_eq!(
            err.to_string(),
            "oracle protocol: target has no register nope"
        );
    }

    #[test]
    fn attribute_lookup_needs_the_whole_name() {
        assert_eq!(attr(r#" name="a" regnum="3""#, "name"), Some("a"));
        assert_eq!(attr(r#" name="a" regnum="3""#, "num"), None);
        assert_eq!(attr(r#" name="a"#, "name"), None);
        assert_eq!(attr(" name=\"a\"", "regnum"), None);
    }

    #[test]
    fn read_expands_the_included_documents() {
        let top = r#"<target><xi:include href="core.xml"/><xi:include href="vfp.xml"/></target>"#;
        let stub = Stub::new(move |p| match p.split(':').nth(3) {
            Some("target.xml") => frame(&format!("l{top}")),
            Some("core.xml") => frame(&format!("l{CORE}")),
            _ => frame(&format!("l{VFP}")),
        });
        let mut rsp = Rsp::new(stub);
        let regs = RegNumbers::read(&mut rsp).unwrap();
        assert_eq!(regs.get("fpscr").unwrap(), 27);
        let mut broken = Rsp::new(Stub::new(|_| frame("E01")));
        assert!(RegNumbers::read(&mut broken).is_err());
        let top_only = Stub::new(move |p| {
            if p.contains("target.xml") {
                frame(&format!("l{top}"))
            } else {
                frame("E01")
            }
        });
        assert!(RegNumbers::read(&mut Rsp::new(top_only)).is_err());
    }
}
