//! The ink list of the known editor's normalized PDF in the catalog's XMP packet:
//! the document's list, an
//! `rdf:Seq` of structures, each giving an ink's name and its attribute. Read by the engine's
//! `ifpdf_xmp`, properties matched by their namespace URI and local name, never by prefix, in
//! either RDF form (elements or attributes).

/// The namespace URI of the document's ink list property (the foreign format's literal key).
pub(crate) const LIST_NS: &str = "http://ns.esko-graphics.com/grinfo/1.0/";
/// The local name of the document's ink list property.
pub(crate) const LIST_NAME: &str = "inks";
/// The namespace URI of an entry's fields.
pub(crate) const FIELD_NS: &str = "http://ns.esko-graphics.com/inkinfo/1.0/";
/// The field equal to the PDF colorant name.
pub(crate) const NAME_FIELD: &str = "name";
/// The field giving the ink's kind.
pub(crate) const ATTRIBUTE_FIELD: &str = "attribute";

/// One entry of the list: the ink's name and its attribute, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub attribute: String,
}

/// The document's ink list of the decoded packet `xmp`: `Ok` with no entries when there is no
/// packet or no list; `Err` with a note when `ifpdf_xmp::parse` refuses the packet. An entry
/// without both fields as text is skipped.
pub(crate) fn read(xmp: Option<&[u8]>) -> Result<Vec<Entry>, String> {
    let Some(bytes) = xmp else {
        return Ok(Vec::new());
    };
    let packet = ifpdf_xmp::parse(bytes).map_err(|error| format!("the ink list: {error}"))?;
    let Some(list) = packet.get(LIST_NS, LIST_NAME) else {
        return Ok(Vec::new());
    };
    let items: &[ifpdf_xmp::Value] = match &list.value {
        ifpdf_xmp::Value::Seq(items) | ifpdf_xmp::Value::Bag(items) => items,
        _ => &[],
    };
    Ok(items
        .iter()
        .filter_map(|item| {
            let ifpdf_xmp::Value::Struct(fields) = item else {
                return None;
            };
            Some(Entry {
                name: field(fields, NAME_FIELD)?,
                attribute: field(fields, ATTRIBUTE_FIELD)?,
            })
        })
        .collect())
}

/// The text of the field `name` of the namespace [`FIELD_NS`].
fn field(fields: &[ifpdf_xmp::Property], name: &str) -> Option<String> {
    fields
        .iter()
        .find(|field| field.uri == FIELD_NS && field.name == name)
        .and_then(|field| match &field.value {
            ifpdf_xmp::Value::Text(text) => Some(text.clone()),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use crate::testing::{ink_list_broken_pdf, ink_list_pdf};
    use crate::{Applied, Document, FileKind, Reading};

    /// the ink list matched by URI in both RDF forms, against the mixing hints; a packet
    /// the reader refuses gives one note and leaves the rest.
    #[test]
    fn the_ink_list() {
        let info = Document::open(ink_list_pdf())
            .expect("ink_list_pdf opens")
            .info(&Cancel::new());
        let values = info.values();
        let kind = |name: &str| values.inks.get(name).map(|ink| ink.kind.clone());
        // Its own solidity 0 against `opaque`.
        assert_eq!(kind("White"), Some(Applied::Differ));
        // Neither covers.
        assert_eq!(
            kind("Green"),
            Some(Applied::Applied((FileKind::Varnish, 0)))
        );
        // Its only hint is `unspecified`, never compared with the list.
        assert_eq!(
            kind("Die cut"),
            Some(Applied::Applied((FileKind::Technical, 255)))
        );
        // The ink list's word, so not the standard's default.
        assert!(!values.inks["Die cut"].implied());
        // A process ink named in lowercase.
        assert_eq!(kind("Cyan"), Some(Applied::Applied((FileKind::Normal, 0))));
        assert!(!values.inks.contains_key("Nowhere"));
        assert_eq!(values.notes.len(), 1, "{:?}", values.notes);
        assert!(values.notes[0].contains("Gold"), "{:?}", values.notes);

        let broken = Document::open(ink_list_broken_pdf())
            .expect("ink_list_broken_pdf opens")
            .info(&Cancel::new());
        assert!(broken.report.is_ok(), "{:?}", broken.report);
        let refused = broken.values();
        assert_eq!(refused.notes.len(), 1, "{:?}", refused.notes);
        let without_list = |values: &crate::FileValues| {
            values
                .inks
                .iter()
                .map(|(name, ink)| {
                    let readings: Vec<Reading> = ink
                        .readings
                        .iter()
                        .filter(|reading| !matches!(reading, Reading::InkList { .. }))
                        .cloned()
                        .collect();
                    (name.clone(), readings)
                })
                .filter(|(_, readings)| !readings.is_empty())
                .collect::<Vec<_>>()
        };
        assert!(refused.inks.values().all(|ink| {
            !ink.readings
                .iter()
                .any(|reading| matches!(reading, Reading::InkList { .. }))
        }));
        assert_eq!(without_list(refused), without_list(values));
        assert_eq!(refused.order, values.order);
        assert_eq!(broken.screens(), info.screens());
    }
}
