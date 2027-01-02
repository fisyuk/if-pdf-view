//! The test files of the file information, built in code as
//! `tests/engine.rs` builds its PDF, for the tests of this crate and of the crates over it
//! (feature `testing`).

mod cropped;

use std::collections::BTreeMap;

use crate::info::HintFrom;
use crate::{
    Applied, Dot, FileInk, FileKind, FileOrder, FileValues, Origin, Reading, ScreenLabel, Screens,
};

pub use cropped::*;

/// An ICC v2 output profile of the space `space` built by ICC.1:2001-04: the 128-byte header (6.1:
/// the size, `version` as bytes 8–11, class `prtr`, PCS `Lab `, `acsp`), the tag table (6.2), then
/// its `desc` tag, a `textDescriptionType` (6.5.17) `description` with empty Unicode and
/// ScriptCode parts, and `tags`, each from a multiple of 4 bytes.
fn icc(
    description: &str,
    version: [u8; 4],
    space: &[u8; 4],
    tags: Vec<(&[u8; 4], Vec<u8>)>,
) -> Vec<u8> {
    let mut text = description.as_bytes().to_vec();
    text.push(0);
    let mut tag = b"desc".to_vec();
    tag.extend_from_slice(&[0; 4]);
    tag.extend_from_slice(&(text.len() as u32).to_be_bytes());
    tag.extend_from_slice(&text);
    tag.extend_from_slice(&[0; 4]); // Unicode language code
    tag.extend_from_slice(&[0; 4]); // Unicode count
    tag.extend_from_slice(&[0; 2]); // ScriptCode code
    tag.push(0); // ScriptCode count
    tag.extend_from_slice(&[0; 67]); // ScriptCode, always 67 bytes
    let all: Vec<_> = [(b"desc", tag)].into_iter().chain(tags).collect();

    let first = 128 + 4 + 12 * all.len();
    let mut table = (all.len() as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    for (name, tag) in &all {
        data.resize(data.len().next_multiple_of(4), 0);
        table.extend_from_slice(*name);
        table.extend_from_slice(&((first + data.len()) as u32).to_be_bytes());
        table.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        data.extend_from_slice(tag);
    }
    let mut out = ((first + data.len()) as u32).to_be_bytes().to_vec(); // 0–3: the size
    out.extend_from_slice(&[0; 4]); // 4–7: the CMM
    out.extend_from_slice(&version); // 8–11: the version
    out.extend_from_slice(b"prtr"); // 12–15: the class
    out.extend_from_slice(space); // 16–19: the data space
    out.extend_from_slice(b"Lab "); // 20–23: the PCS
    out.extend_from_slice(&[0; 12]); // 24–35: the date
    out.extend_from_slice(b"acsp"); // 36–39: the file signature
    out.resize(128, 0);
    out.extend_from_slice(&table);
    out.extend_from_slice(&data);
    out
}

/// A CMYK profile of a header and a description alone: no color can be made by it.
fn profile(description: &str, version: [u8; 4]) -> Vec<u8> {
    icc(description, version, b"CMYK", Vec::new())
}

/// A `lut8Type` (ICC.1:2001-04, 6.5.7) of `inputs` channels to the channels of `nodes`, on a grid of
/// 2 whose nodes stand with the last channel changing first; its matrix and curves are the identity.
fn lut8(inputs: u8, nodes: &[impl AsRef<[u8]>]) -> Vec<u8> {
    assert_eq!(nodes.len(), 1 << inputs, "a node for each corner");
    let outputs = nodes.first().map_or(0, |node| node.as_ref().len());
    let mut out = b"mft1".to_vec();
    out.extend_from_slice(&[0, 0, 0, 0, inputs, outputs as u8, 2, 0]);
    for at in 0..9 {
        let one = if at % 4 == 0 { 1u32 << 16 } else { 0 };
        out.extend_from_slice(&one.to_be_bytes());
    }
    let curves = |channels: usize| (0..channels).flat_map(|_| 0..=255u8);
    out.extend(curves(usize::from(inputs)));
    out.extend(nodes.iter().flat_map(AsRef::as_ref));
    out.extend(curves(outputs));
    out
}

/// The data of a tag `XYZType` (ICC.1:2001-04, 6.5.26) of one color.
fn white_point(white: [f64; 3]) -> Vec<u8> {
    let words = white.map(|v| ((v * 65536.0) as u32).to_be_bytes());
    [b"XYZ \0\0\0\0", words.as_flattened()].concat()
}

/// A small CMYK profile a picture can be made by, both ways: a yellowish gray paper with pale inks,
/// so that its colors are far from the built-in ISO Coated v2. Another `description` is another
/// profile.
pub fn cmyk_profile(description: &str) -> Vec<u8> {
    profile_of_black(description, 0.7)
}

/// [`cmyk_profile`] with other tables: its black is paler, so a color goes to other inks.
pub fn pale_cmyk_profile(description: &str) -> Vec<u8> {
    profile_of_black(description, 0.35)
}

/// [`cmyk_profile`] whose black takes the part `black` of the light.
pub fn profile_of_black(description: &str, black: f32) -> Vec<u8> {
    // The PCS as 8 bits (ICC.1:2001-04, 6.5.7): L of 0 to 100 as 0 to 255, a and b plus 128.
    let paper: Vec<[u8; 3]> = (0..16u8)
        .map(|corner| {
            let [c, m, y, k] = [8, 4, 2, 1].map(|bit| f32::from(u8::from(corner & bit != 0)));
            let light = 1.0 - black * k;
            let l = (85.0 - 15.0 * (c + m + y)) * light;
            let a = (40.0 * m - 30.0 * c) * light;
            let b = (15.0 + 45.0 * y - 45.0 * c) * light;
            [l * 2.55, a + 128.0, b + 128.0].map(|v| v.round() as u8)
        })
        .collect();
    let inks: Vec<[u8; 4]> = (0..8u8)
        .map(|corner| {
            let [light, red, yellow] = [4, 2, 1].map(|bit| corner & bit != 0);
            [!red, red, yellow, !light].map(|on| if on { 255 } else { 0 })
        })
        .collect();
    icc(
        description,
        [0x02, 0x40, 0x00, 0x00],
        b"CMYK",
        vec![
            (b"wtpt", white_point([0.62, 0.66, 0.44])),
            (b"A2B0", lut8(4, &paper)),
            (b"B2A0", lut8(3, &inks)),
        ],
    )
}

/// The inks of the wide profile the tests share, in the order of its channels, each by its name and
/// the Lab of its solid: no two of the four of process stand where they do in CMYK, and Varnish has
/// the hue of no ink of a press.
pub const WIDE_INKS: [(&str, [f32; 3]); 6] = [
    ("Violet", [40.0, 45.0, -55.0]),
    ("Black", [16.0, 0.0, 0.0]),
    ("Cyan", [55.0, -37.0, -50.0]),
    ("Yellow", [89.0, -5.0, 93.0]),
    ("Magenta", [48.0, 74.0, -3.0]),
    ("Varnish", [70.0, -30.0, 30.0]),
];

/// A print profile of the inks `inks`, five to seven, in the order of its channels: each its name and
/// the Lab of its solid, the names in the tag `clrt` (ICC.1:2022, 10.5) where `named`. Its paper is
/// L* 100, and inks over one another darken and color it by the sum of what each does alone.
pub fn wide_profile(description: &str, inks: &[(&str, [f32; 3])], named: bool) -> Vec<u8> {
    let count = inks.len() as u8;
    // The channel `at` of a node: the last one changes first.
    let on = |node: usize, at: usize| (node >> (inks.len() - 1 - at)) & 1 == 1;
    let nodes: Vec<[u8; 3]> = (0..1usize << inks.len())
        .map(|node| {
            let laid = (inks.iter().enumerate()).filter(|(at, _)| on(node, *at));
            let [l, a, b] = laid.fold([100.0f32, 0.0, 0.0], |[l, a, b], (_, (_, ink))| {
                [l + ink[0] - 100.0, a + ink[1], b + ink[2]]
            });
            let [a, b] = [a, b].map(|v| v.clamp(-120.0, 120.0) + 128.0);
            // The engine refuses a last node of the code 0, 0, 0.
            [l.max(5.0) * 2.55, a, b].map(|v| v.round() as u8)
        })
        .collect();
    // From Lab the darkest ink alone, by lightness: it serves the black point.
    let darkest = (inks.iter().enumerate()).min_by(|(_, a), (_, b)| a.1[0].total_cmp(&b.1[0]));
    let black = darkest.map(|(at, _)| at);
    let back: Vec<Vec<u8>> = (0..8u8)
        .map(|corner| {
            let dark = corner & 4 == 0;
            let ink = |at| if dark && Some(at) == black { 255 } else { 0 };
            (0..inks.len()).map(ink).collect()
        })
        .collect();
    let mut names = b"clrt\0\0\0\0".to_vec();
    names.extend_from_slice(&u32::from(count).to_be_bytes());
    for (name, [l, a, b]) in inks {
        let mut field = name.as_bytes().to_vec();
        field.resize(32, 0);
        names.extend_from_slice(&field);
        // 16 bits of a version 2 profile: L* 100 is FF00, a* and b* of 0 are 8000.
        for word in [l * 652.8, (a + 128.0) * 256.0, (b + 128.0) * 256.0] {
            names.extend_from_slice(&(word.round() as u16).to_be_bytes());
        }
    }
    let mut tags = vec![
        (b"wtpt", white_point([0.9642, 1.0, 0.8249])),
        (b"A2B0", lut8(count, &nodes)),
        (b"B2A0", lut8(3, &back)),
    ];
    if named {
        tags.push((b"clrt", names));
    }
    let space = [b'0' + count, b'C', b'L', b'R'];
    icc(description, [0x02, 0x40, 0x00, 0x00], &space, tags)
}

/// A profile of a header and a description alone, of the space `space` (its ICC signature).
pub fn profile_of(description: &str, space: &[u8; 4]) -> Vec<u8> {
    icc(description, [0x02, 0x10, 0x00, 0x00], space, Vec::new())
}

/// The profile of an output intent of [`intents_page_pdf`].
#[derive(Clone)]
pub enum Embedded {
    /// The intent names a condition alone.
    None,
    /// `/DestOutputProfileRef` and nothing in the file.
    External,
    Profile(Vec<u8>),
    /// A stream whose filter's data are not that filter's.
    Undecodable,
    /// A stream of an image filter.
    Image,
}

/// One empty page and the output intents of the catalog, each a subtype and its profile, in order.
pub fn intents_pdf(intents: &[(&str, Embedded)]) -> Vec<u8> {
    let custom = intents
        .iter()
        .map(|(subtype, embedded)| (*subtype, "Custom", embedded.clone()));
    intents_page_pdf(&custom.collect::<Vec<_>>(), "<< >>", "", Vec::new())
}

/// A page of 200 × 100 points for the printing condition of `profile`, embedded in a `GTS_PDFX`
/// intent, or without an output intent: DeviceCMYK 20/40/60/10 over its left half, the spot ink
/// "Spot" at 70 % over its right one.
pub fn printed_pdf(profile: Option<Vec<u8>>) -> Vec<u8> {
    let resources = format!(
        "<< /ColorSpace << /S {} >> >>",
        separation("Spot", [0.0, 0.6, 0.9, 0.0])
    );
    let content = "0.2 0.4 0.6 0.1 k 0 0 100 100 re f /S cs 0.7 scn 100 0 100 100 re f";
    let intent = profile.map(|profile| ("GTS_PDFX", "Custom", Embedded::Profile(profile)));
    intents_page_pdf(intent.as_slice(), &resources, content, Vec::new())
}

/// The page of [`printed_pdf`] in colors a drawing converts: ICCBased CMYK 20/40/60/10 of `profile`
/// itself, the output intent's, over its left half, DeviceRGB over its right one.
pub fn converted_pdf(profile: &[u8]) -> Vec<u8> {
    // The first embedded profile is object 5.
    let resources = "<< /ColorSpace << /I [/ICCBased 5 0 R] >> >>";
    let content = "/I cs 0.2 0.4 0.6 0.1 sc 0 0 100 100 re f 0.2 0.5 0.8 rg 100 0 100 100 re f";
    let intent = ("GTS_PDFX", "Custom", Embedded::Profile(profile.to_vec()));
    intents_page_pdf(&[intent], resources, content, Vec::new())
}

/// A page of 240 × 100 points of three fields side by side in one dark DeviceRGB: the first leaves
/// black point compensation to the program, the second asks for it (`/UseBlackPtComp /ON`, ISO
/// 32000-2, 8.6.5.9), the third forbids it (`/OFF`).
pub fn black_points_pdf() -> Vec<u8> {
    let resources = "<< /ExtGState << /On << /UseBlackPtComp /ON >> \
                     /Off << /UseBlackPtComp /OFF >> >> >>";
    let content = "0.1 0.1 0.1 rg 0 0 80 100 re f /On gs 80 0 80 100 re f \
                   /Off gs 160 0 80 100 re f";
    pages_pdf(240.0, 100.0, &[(resources.into(), content.into())])
}

/// A page of 200 × 100 points of `content` with `resources`, the objects these name, numbered from 5,
/// and the output intents of the catalog, each its subtype, its condition identifier and its profile,
/// in order; an empty subtype or identifier is not written.
pub fn intents_page_pdf(
    intents: &[(&str, &str, Embedded)],
    resources: &str,
    content: &str,
    objects: Vec<Vec<u8>>,
) -> Vec<u8> {
    let mut streams = objects;
    let mut listed = String::new();
    for (subtype, identifier, embedded) in intents {
        let body = match embedded {
            Embedded::None | Embedded::External => None,
            Embedded::Profile(bytes) => Some(icc_stream(bytes)),
            Embedded::Undecodable => Some(stream("/N 4 /Filter /FlateDecode", b"no deflate")),
            Embedded::Image => Some(stream("/N 4 /Filter /DCTDecode", b"no profile")),
        };
        let profile = match body {
            Some(body) => {
                streams.push(body);
                format!("/DestOutputProfile {} 0 R", 4 + streams.len())
            }
            None if matches!(embedded, Embedded::External) => {
                "/DestOutputProfileRef << /ProfileName (Elsewhere) >>".to_string()
            }
            None => String::new(),
        };
        let subtype = match *subtype {
            "" => String::new(),
            subtype => format!("/S /{subtype}"),
        };
        let identifier = match *identifier {
            "" => String::new(),
            identifier => format!("/OutputConditionIdentifier ({identifier})"),
        };
        listed.push_str(&format!(
            "<< /Type /OutputIntent {subtype} {identifier} {profile} >> "
        ));
    }
    let catalog = match intents {
        [] => String::new(),
        _ => format!("/OutputIntents [{listed}]"),
    };
    catalog_pdf(&catalog, resources, content, streams)
}

/// A page of 200 × 100 points for CMYK print with all that View warns of: DeviceCMYK, DeviceRGB and
/// Lab side by side, and two output intents of other profiles, PDF/A's "Newsprint 26" before PDF/X's
/// "Coated 39", which is the one a picture is made by.
pub fn mixed_colors_pdf() -> Vec<u8> {
    let resources = "<< /ColorSpace << /L [/Lab << /WhitePoint [0.9642 1 0.8249] \
                     /Range [-128 127 -128 127] >>] >> >>";
    let content = "0 0 0 1 k 0 0 60 100 re f 0.8 0.2 0.1 rg 70 0 60 100 re f \
                   /L cs 60 -40 30 sc 140 0 60 100 re f";
    let whole = |name: &str| Embedded::Profile(cmyk_profile(name));
    let intents = [
        ("GTS_PDFA1", "Custom", whole("Newsprint 26")),
        ("GTS_PDFX", "Custom", whole("Coated 39")),
    ];
    intents_page_pdf(&intents, resources, content, Vec::new())
}

/// A page of 200 × 100 points without an output intent, of equal fields side by side, each painted
/// whole by its paints in order, one over another: what stands before the path of the field. The
/// paints have the color spaces `/P0`, `/P1` … of `profiles`, each its bytes and more of its
/// stream's dictionary, and `/S`, the spot ink "Spot"; the graphics states `/Half`, opacity 0.5,
/// and `/Over`, overprint of mode 1.
pub fn fields_pdf(profiles: &[(&[u8], &str)], fields: &[&[&str]]) -> Vec<u8> {
    fields_of(&[], profiles, fields, ("", ""), Vec::new())
}

/// [`fields_pdf`] for the printing condition of `intent`, embedded in a `GTS_PDFX` intent, or
/// without one: the pages' contents and objects are the same under any. Beside its spaces the paints
/// have `/L`, a Lab one, `/G`, a CalGray one, and `/Im`, an image of 2 × 2 pixels in DeviceRGB.
pub fn fields_for_pdf(
    intent: Option<&[u8]>,
    profiles: &[(&[u8], &str)],
    fields: &[&[&str]],
) -> Vec<u8> {
    let intent = intent.map(|profile| ("GTS_PDFX", "Custom", Embedded::Profile(profile.to_vec())));
    let spaces = "/L [/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-128 127 -128 127] >>] \
                  /G [/CalGray << /WhitePoint [0.9505 1 1.089] /Gamma 2.2 >>]";
    let image = format!("/XObject << /Im {} 0 R >>", 5 + profiles.len());
    let pixels = [230, 40, 30, 40, 200, 60, 30, 60, 210, 120, 110, 40];
    let body = "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
                /BitsPerComponent 8";
    let objects = vec![stream(body, &pixels)];
    fields_of(
        intent.as_slice(),
        profiles,
        fields,
        (spaces, &image),
        objects,
    )
}

/// The page of [`fields_pdf`] with the output intents `intents`, more color spaces and resources,
/// and the objects these name, numbered after the profiles.
fn fields_of(
    intents: &[(&str, &str, Embedded)],
    profiles: &[(&[u8], &str)],
    fields: &[&[&str]],
    (more_spaces, more): (&str, &str),
    more_objects: Vec<Vec<u8>>,
) -> Vec<u8> {
    let spaces: String = (0..profiles.len())
        .map(|at| format!("/P{at} [/ICCBased {} 0 R] ", 5 + at))
        .collect();
    let resources = format!(
        "<< /ColorSpace << {spaces} /S {} {more_spaces} >> /ExtGState << /Half << /ca 0.5 >> \
         /Over << /op true /OP true /OPM 1 >> >> {more} >>",
        separation("Spot", [0.0, 0.6, 0.9, 0.0])
    );
    let width = 200.0 / fields.len() as f32;
    let content: String = (fields.iter().enumerate())
        .flat_map(|(at, paints)| paints.iter().map(move |paint| (at as f32 * width, paint)))
        .map(|(x, paint)| format!("q {paint} {x} 0 {width} 100 re f Q "))
        .collect();
    let objects = (profiles.iter())
        .map(|(profile, more)| stream(&format!("/N 4 {more}"), profile))
        .chain(more_objects)
        .collect();
    intents_page_pdf(intents, &resources, &content, objects)
}

/// Five pages of 300 × 200 points for CMYK print by "Coated FOGRA39": page 1 has objects with
/// "Uncoated yellowish 2015", an image half under a shadow, a path, a text, a form in a group at half
/// opacity and a black that overprints (mode 1) a field of DeviceCMYK, beside fields with the output
/// intent's profile, of DeviceCMYK and of DeviceRGB; pages 2, 4 and 5 a field with "Newsprint 26";
/// page 3 is empty.
pub fn two_profiles_pdf() -> Vec<u8> {
    let first = "/P0 cs 0.1 0.6 0.8 0.05 sc 110 110 50 70 re f \
                 BT /T 48 Tf 0 0 0 1 sc 180 120 Td (Aa) Tj ET \
                 q 70 0 0 70 20 110 cm /I Do Q q /Shade gs 0 0 0 1 k 55 100 45 60 re f Q \
                 q /Half gs /G Do Q \
                 /P2 cs 0.6 0.1 0.3 0 sc 80 20 40 70 re f \
                 0.6 0.1 0.3 0 k 130 20 40 70 re f 0.2 0.5 0.8 rg 180 20 40 70 re f \
                 0.1 0.2 0.5 0 k 230 20 50 70 re f \
                 q /Over gs /P0 cs 0 0 0 0.8 sc 240 30 30 50 re f Q";
    let field = "/P1 cs 0.8 0.3 0.1 0.1 sc 30 30 240 140 re f";
    let contents = [first, field, "", field, field];
    // Pages from object 3, each with its content; then what they share.
    let shared = 3 + 2 * contents.len();
    let at = |index: usize| shared + index;
    let resources = format!(
        "<< /ColorSpace << /P0 [/ICCBased {} 0 R] /P1 [/ICCBased {} 0 R] /P2 [/ICCBased {} 0 R] >> \
         /XObject << /I {} 0 R /G {} 0 R >> /Font << /T << /Type /Font /Subtype /Type1 \
         /BaseFont /Helvetica >> >> /ExtGState << /Half << /ca 0.5 >> \
         /Shade << /ca 0.4 /BM /Multiply >> /Over << /op true /OP true /OPM 1 >> >> >>",
        at(0),
        at(1),
        at(2),
        at(3),
        at(4)
    );
    let kids: String = (0..contents.len())
        .map(|index| format!("{} 0 R ", 3 + 2 * index))
        .collect();
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX \
             /OutputConditionIdentifier (FOGRA39) /DestOutputProfile {} 0 R >>] >>",
            at(2)
        )
        .into_bytes(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            contents.len()
        )
        .into_bytes(),
    ];
    for (index, content) in contents.iter().enumerate() {
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources {resources} \
             /Contents {} 0 R >>",
            4 + 2 * index
        );
        objects.push(page.into_bytes());
        objects.push(stream("", content.as_bytes()));
    }
    let space = format!("[/ICCBased {} 0 R]", at(0));
    let samples = [
        [40, 150, 200, 20],
        [160, 60, 20, 30],
        [20, 40, 180, 0],
        [90, 90, 90, 90],
    ];
    objects.extend([
        icc_stream(&pale_cmyk_profile("Uncoated yellowish 2015")),
        icc_stream(&pale_cmyk_profile("Newsprint 26")),
        icc_stream(&cmyk_profile("Coated FOGRA39")),
        stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
                 /ColorSpace {space}"
            ),
            &samples.concat(),
        ),
        stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 300 200] /Resources << /ColorSpace << \
                 /C {space} >> >> /Group << /S /Transparency /I true >>"
            ),
            b"/C cs 0 0 0 0.6 sc 20 20 50 70 re f",
        ),
    ]);
    objects.push(b"<< /GTS_PDFXVersion (PDF/X-3:2003) >>".to_vec());
    assemble(&objects, &format!(" /Info {} 0 R", objects.len()))
}

/// A page of 200 × 100 points whose one use of the CMYK profile `profile` is the space of a
/// transparency group, or with `mask` the colors of a soft mask over a field of DeviceCMYK.
pub fn inner_profile_pdf(profile: &[u8], mask: bool) -> Vec<u8> {
    let (group, colors, content) = if mask {
        (
            "/DeviceCMYK",
            "<< /P [/ICCBased 5 0 R] >>",
            "/P cs 0 0 0 0.5 sc",
        )
    } else {
        ("[/ICCBased 5 0 R]", "<< >>", "0.2 0.4 0.6 0.1 k")
    };
    let dict = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Resources << /ColorSpace {colors} >> \
         /Group << /S /Transparency /I true /CS {group} >>"
    );
    let form = stream(&dict, format!("{content} 0 0 200 100 re f").as_bytes());
    let resources = "<< /XObject << /F 6 0 R >> /ExtGState << /M << /SMask << /Type /Mask \
                     /S /Luminosity /G 6 0 R >> >> /H << /ca 0.5 >> >> >>";
    let content = if mask {
        "/M gs 0.2 0.4 0.6 0.1 k 0 0 200 100 re f"
    } else {
        "/H gs /F Do"
    };
    intents_page_pdf(&[], resources, content, vec![icc_stream(profile), form])
}

/// The stream object of a profile, `/N` by its data space (ICC.1:2022, 7.2.6).
pub fn icc_stream(profile: &[u8]) -> Vec<u8> {
    let components = match profile.get(16..20) {
        Some(b"GRAY") => 1,
        Some(b"CMYK") => 4,
        _ => 3,
    };
    stream(&format!("/N {components}"), profile)
}

/// The group of a luminosity mask, a form of 200 × 100 points painted by `content`.
#[cfg(test)]
pub(crate) fn mask_form(content: &str) -> Vec<u8> {
    let dict = "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Resources << >> \
                /Group << /S /Transparency /CS /DeviceRGB >>";
    stream(dict, content.as_bytes())
}

/// A stream object's body: the dictionary `dict` with its `/Length`, then the bytes.
pub fn stream(dict: &str, bytes: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", bytes.len()).into_bytes();
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A page of [`objects_pages_pdf`]: more entries of its dictionary, its resources, its content.
pub type ObjectsPage = [String; 3];

/// A PDF of pages of 200 × 100 points with `objects`, numbered from 3, and more entries of the
/// catalog.
pub fn objects_pages_pdf(catalog: &str, objects: Vec<Vec<u8>>, pages: &[ObjectsPage]) -> Vec<u8> {
    let first = 3 + objects.len();
    let kids: String = (0..pages.len())
        .map(|index| format!("{} 0 R ", first + 2 * index))
        .collect();
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).into_bytes(),
    ];
    all.extend(objects);
    for (index, [entries, resources, content]) in pages.iter().enumerate() {
        all.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] {entries} \
                 /Resources {resources} /Contents {} 0 R >>",
                first + 2 * index + 1
            )
            .into_bytes(),
        );
        all.push(stream("", content.as_bytes()));
    }
    assemble(&all, "")
}

/// A form of 200 × 100 points, `entries` more of its dictionary.
pub fn form(entries: &str, resources: &str, content: &str) -> Vec<u8> {
    let dict = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Resources {resources} {entries}"
    );
    stream(&dict, content.as_bytes())
}

/// The color a JPEG 2000 file declares (ISO/IEC 15444-1, I.5.3.3, the box `colr`).
pub enum Jp2Color {
    /// No such box.
    None,
    Enumerated(u32),
    Profile(Vec<u8>),
}

/// An image XObject without `/ColorSpace` of a JPEG 2000 file of 8 × 8 samples, each 128 of 255 in
/// each of `components`, with `more` bytes of data that mean nothing. The code stream (ISO/IEC
/// 15444-1, annex A) has one tile of one resolution without loss; with every sample at the level
/// shift its packets, one a component, are empty.
pub fn jpeg2000(components: u8, color: &Jp2Color, more: usize) -> Vec<u8> {
    let numbers = |numbers: &[u32]| -> Vec<u8> {
        (numbers.iter().flat_map(|number| number.to_be_bytes())).collect()
    };
    let count = u16::from(components).to_be_bytes();
    let mut data = b"\xff\x4f\xff\x51".to_vec(); // SOC, SIZ
    data.extend((38 + 3 * u16::from(components)).to_be_bytes());
    data.extend([0, 0]);
    data.extend(numbers(&[8, 8, 0, 0, 8, 8, 0, 0]));
    data.extend(count);
    data.extend([7, 1, 1].repeat(usize::from(components)));
    data.extend(b"\xff\x52\x00\x0c\x00\x00\x00\x01\x00\x00\x04\x04\x00\x01"); // COD
    data.extend(b"\xff\x5c\x00\x04\x40\x40"); // QCD
    data.extend(b"\xff\x90\x00\x0a\x00\x00"); // SOT
    data.extend(numbers(&[14 + u32::from(components) + more as u32]));
    data.extend(b"\x00\x01\xff\x93"); // SOD
    data.extend(std::iter::repeat_n(0x80, usize::from(components)));
    data.extend(std::iter::repeat_n(0, more));
    data.extend(b"\xff\xd9"); // EOC

    let boxed = |name: &[u8; 4], body: &[u8]| {
        let mut out = numbers(&[8 + body.len() as u32]);
        out.extend(name);
        out.extend(body);
        out
    };
    let declared = match color {
        Jp2Color::None => Vec::new(),
        Jp2Color::Enumerated(space) => {
            boxed(b"colr", &[&[1, 0, 0], &numbers(&[*space])[..]].concat())
        }
        Jp2Color::Profile(profile) => boxed(b"colr", &[&[2, 0, 0], &profile[..]].concat()),
    };
    let header = [&numbers(&[8, 8])[..], &count, &[7, 7, 0, 0]].concat();
    let file = [
        boxed(b"jP  ", b"\r\n\x87\n"),
        boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
        boxed(b"jp2h", &[boxed(b"ihdr", &header), declared].concat()),
        boxed(b"jp2c", &data),
    ];
    let dict = "/Type /XObject /Subtype /Image /Width 8 /Height 8 /Filter /JPXDecode";
    stream(dict, &file.concat())
}

/// A page for CMYK print whose one isolated RGB group places a form of 50 fills `times` over.
pub fn repeats_pdf(times: usize) -> Vec<u8> {
    let fills: String = (0..50)
        .map(|at| format!("0 0 0 {} k {at} 0 1 1 re f\n", f64::from(at) / 50.0))
        .collect();
    let placed: String = (0..times)
        .map(|at| format!("q 1 0 0 1 {} {} cm /F Do Q\n", at % 150, at / 150))
        .collect();
    let objects = vec![
        form("", "<< >>", &fills),
        form(
            "/Group << /S /Transparency /I true /CS /DeviceRGB >>",
            "<< /XObject << /F 3 0 R >> >>",
            &placed,
        ),
    ];
    let page = ["", "<< /XObject << /G 4 0 R >> >>", "/G Do"].map(String::from);
    objects_pages_pdf("", objects, &[page])
}

/// A page of `count` images of JPEG 2000 data of `bytes` each without `/ColorSpace`, in DeviceRGB.
pub fn jpeg2000_pdf(count: usize, bytes: usize) -> Vec<u8> {
    let objects = (0..count).map(|_| jpeg2000(3, &Jp2Color::Enumerated(16), bytes));
    let names: String = (0..count)
        .map(|at| format!("/I{at} {} 0 R ", 3 + at))
        .collect();
    let content: String = (0..count)
        .map(|at| format!("q 10 0 0 10 {} 0 cm /I{at} Do Q\n", 10 * at))
        .collect();
    let page = [
        String::new(),
        format!("<< /XObject << {names} >> >>"),
        content,
    ];
    objects_pages_pdf("", objects.collect(), &[page])
}

/// The file with the output intent's `/S` given as `subtype` and its profile as `icc`: header, body, cross-reference
/// table and trailer (ISO 32000-1, 7.5); the offsets of the table are counted from the bytes
/// written.
fn file(subtype: &str, icc: &[u8]) -> Vec<u8> {
    let page_1 = b"0 0 0 1 k 10 10 50 50 re f /CS0 cs 1 sc 70 10 50 50 re f \
BT /F1 12 Tf 10 100 Td (A) Tj ET /CS1 cs 0 0 0 1 sc 130 10 50 50 re f";
    let page_2 = b"/CS0 cs";
    let objects: Vec<Vec<u8>> =
        vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /Type /OutputIntent /S {subtype} \
             /OutputConditionIdentifier (FOGRA39) /DestOutputProfile 9 0 R >>] >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /BleedBox [10 10 290 190] \
/TrimBox [20 30 280 180] /Rotate 90 /UserUnit 2 /Resources << /ColorSpace << /CS0 \
[/Separation /Spot#20Red /DeviceCMYK 7 0 R] /CS1 [/ICCBased 11 0 R] >> /Font << /F1 8 0 R >> >> \
/Contents 5 0 R >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /ColorSpace << \
/CS0 [/Separation /Unused /DeviceCMYK 7 0 R] >> >> /Contents 6 0 R >>"
            .to_vec(),
        stream("", page_1),
        stream("", page_2),
        b"<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 1 0] /N 1 >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream("/N 4", icc),
        b"<< /GTS_PDFXVersion (PDF/X-3:2002) >>".to_vec(),
        stream("/N 4", &profile("Test Object CMYK", [0x02, 0x40, 0x00, 0x00])),
    ];
    assemble(&objects, " /Info 10 0 R")
}

/// A PDF of `objects` numbered from 1 (ISO 32000-2:2020, 7.5): header, body, cross-reference
/// table, a trailer with `/Root 1 0 R` and `extra`.
pub(crate) fn assemble(objects: &[Vec<u8>], extra: &str) -> Vec<u8> {
    let mut pdf = b"%PDF-1.6\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R{extra} >>\nstartxref\n{xref}\n%%EOF\n")
            .as_bytes(),
    );
    pdf
}

/// One empty page in a file of under 1 KB whose cross-reference stream (ISO 32000-2:2020,
/// 7.5.8) declares in `/Size` the least number of entries the engine refuses, and holds five rows.
pub fn many_entries_pdf() -> Vec<u8> {
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 300 200] >>".to_vec(),
    ];
    let mut pdf = b"%PDF-1.6\n".to_vec();
    // Rows of `/W [1 4 1]`: the free object 0, then the objects and the stream itself.
    let mut rows = vec![0, 0, 0, 0, 0, 255];
    let row = |rows: &mut Vec<u8>, at: usize| {
        rows.push(1);
        rows.extend_from_slice(&u32::try_from(at).unwrap_or(u32::MAX).to_be_bytes());
        rows.push(0);
    };
    for (index, body) in objects.iter().enumerate() {
        row(&mut rows, pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    row(&mut rows, xref);
    let size = ifpdf_model::Limits::default().entries + 2;
    let dict = format!("/Type /XRef /Size {size} /Index [0 5] /W [1 4 1] /Root 1 0 R");
    pdf.extend_from_slice(b"4 0 obj\n");
    pdf.extend_from_slice(&stream(&dict, &rows));
    pdf.extend_from_slice(format!("\nendobj\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    pdf
}

/// A PDF whose catalog holds arrays nested 100 deep, past the engine's `Limits::depth`.
#[cfg(test)]
pub(crate) fn deep_pdf() -> Vec<u8> {
    let nest = format!("{}{}", "[".repeat(100), "]".repeat(100));
    assemble(
        &[
            format!("<< /Type /Catalog /Pages 2 0 R /Deep {nest} >>").into_bytes(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Resources << >> /MediaBox [0 0 300 200] >>".to_vec(),
        ],
        "",
    )
}

/// Two pages. Page 1: MediaBox `[0 0 300 200]`, BleedBox `[10 10 290 190]`, TrimBox
/// `[20 30 280 180]`, `/Rotate 90`, `/UserUnit 2`; fills in DeviceCMYK and in the Separation
/// `Spot Red` (alternate DeviceCMYK, a type 2 function to `[0 1 1 0]`), one glyph of Helvetica,
/// not embedded, and a fill in an `ICCBased` space of an ICC v2.4 profile "Test Object CMYK"
/// painting `0 0 0 1` as the DeviceCMYK fill. Page 2: MediaBox `[0 0 300 200]` alone; it sets the
/// Separation `Unused` and paints nothing. One `GTS_PDFX` output intent `FOGRA39` with an ICC v2.1
/// profile "Test CMYK"; `/Info` `/GTS_PDFXVersion (PDF/X-3:2002)`.
pub fn info_pdf() -> Vec<u8> {
    file("/GTS_PDFX", &intent_icc())
}

/// [`info_pdf`], whose output intent is left out for its damaged profile, with a sound one of the same
/// description: for what is not about the intent.
pub fn info_pdf_sound() -> Vec<u8> {
    file("/GTS_PDFX", &cmyk_profile("Test CMYK"))
}

/// The profile of the output intent of [`info_pdf`]: its description, and no table to convert by.
fn intent_icc() -> Vec<u8> {
    profile("Test CMYK", [0x02, 0x10, 0x00, 0x00])
}

/// [`info_pdf`] with the output intent's `/S 5`, which the engine's gs reading keeps as an intent
/// with no `/S`.
pub fn info_pdf_broken() -> Vec<u8> {
    file("5", &intent_icc())
}

///
///
/// 1. a fill in a Separation whose tint function gives 2 outputs over DeviceCMYK (ISO 32000-2,
///    8.6.6.4: it needs 4); since the engine's 0.5.0 its repair skips the `cs` and keeps the
///    color set before, with a note and no record (engine `CHANGELOG.md`, 0.5.0, "Changed");
/// 2. an image XObject whose `/ColorSpace` is `/Pattern` (ISO 32000-2, Table 87: not allowed);
/// 3. a Link annotation with `/Rect [10 10 90 90]` and an appearance, whose `/Border` is a number
///    (ISO 32000-2, Table 166: an array), the engine's own case of an annotation it leaves out;
///
/// 4. a fill in DeviceN `[/All]` (ISO 32000-2, 8.6.6.5: the name All shall not be used);
/// 5. an inline image inside an optional content group that is off by default;
/// 6. a clean fill in DeviceCMYK.
pub fn omissions_pdf() -> Vec<u8> {
    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0] /C1 [1 1] /N 1 >>";
    let black = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 1] /N 1 >>";
    let pages: [(String, &[u8]); 6] = [
        (
            format!("/ColorSpace << /S [/Separation /Two /DeviceCMYK {tint}] >>"),
            b"/S cs 1 scn 10 10 80 80 re f",
        ),
        (
            "/XObject << /Im 15 0 R >>".to_string(),
            b"q 80 0 0 80 10 10 cm /Im Do Q",
        ),
        (String::new(), b"0 0 0 1 k 10 10 20 20 re f"),
        (
            format!("/ColorSpace << /A [/DeviceN [/All] /DeviceCMYK {black}] >>"),
            b"/A cs 1 scn 10 10 80 80 re f",
        ),
        (
            "/Properties << /L 18 0 R >>".to_string(),
            b"/OC /L BDC q 80 0 0 80 10 10 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x80 EI Q EMC",
        ),
        (String::new(), b"0 0 0 1 k 10 10 80 80 re f"),
    ];
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [18 0 R] /D << /OFF [18 0 R] >> \
>> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R 8 0 R] /Count 6 >>".to_vec(),
    ];
    for (index, (resources, _)) in pages.iter().enumerate() {
        let annots = if index == 2 { " /Annots [16 0 R]" } else { "" };
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << {resources} >> \
                 /Contents {} 0 R{annots} >>",
                9 + index
            )
            .into_bytes(),
        );
    }
    for (_, content) in &pages {
        objects.push(stream("", content));
    }
    objects.extend([
        stream(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /Pattern \
             /BitsPerComponent 8",
            &[0x80],
        ),
        b"<< /Type /Annot /Subtype /Link /F 4 /Rect [10 10 90 90] /Border 5 /AP << /N 17 0 R >> >>"
            .to_vec(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 80 80]",
            b"0 0 0 1 k 0 0 80 80 re f",
        ),
        b"<< /Type /OCG /Name (Hidden) >>".to_vec(),
    ]);
    assemble(&objects, "")
}

///
///
/// - a clean fill at `[10 80 90 92]`;
/// - under a `gs` of `/Nope` an image of 2 × 2 gray samples at `[60 40 90 70]`, whose
///   `/DCTDecode` data is no JPEG: its dictionary reads, so it is lost only when it is opened, and
///   a window it does not touch has its repair and not its omission;
/// - a fill at `[10 40 30 60]` whose width is written `.2e2` (ISO 32000-2, 7.3.3: a real has no
///   exponent);
/// - after a `cs` of `/Nope` three fills of 20 × 20 at y 10.
pub fn repairs_pdf() -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /XObject << /Im 5 0 \
R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream(
            "",
            b"0 0.8 0.6 0 k 10 80 80 12 re f \
              q /Nope gs q 30 0 0 30 60 40 cm /Im Do Q Q \
              10 40 .2e2 20 re f \
              /Nope cs 10 10 20 20 re f 40 10 20 20 re f 70 10 20 20 re f",
        ),
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /DCTDecode",
            b"\xFF\xD8\xFF\xD9",
        ),
    ];
    assemble(&objects, "")
}




pub fn devicen_sc_pdf() -> Vec<u8> {
    let space = "/ColorSpace << /D [/DeviceN [/A /B] /DeviceCMYK 5 0 R] >>";
    let form = stream(
        &format!("/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Resources << {space} >>"),
        b"/D cs 1 1 sc 110 10 80 80 re f",
    );
    catalog_pdf(
        "",
        &format!("<< {space} /XObject << /F 6 0 R >> >>"),
        "/D cs 1 1 sc 10 10 80 80 re f /F Do",
        vec![two_to_cmyk(), form],
    )
}

///
///
///
/// 1. a color set by `sc`, where the standard gives a Separation color `scn` (ISO 32000-2, 8.6.8), for
///    the fills `[20 20 50 50]` and `[60 20 90 50]`, set so again for `[100 20 130 50]`; then the form
///    11, which sets it so itself for `[140 20 170 50]`;
/// 2. the empty forms 12, `/BBox [0 0 80 0]` at (60, 100), and 13, `/BBox [0 0 0 0]` at (30, 30);
/// 3. the form 12 at (60, 100) alone;
/// 4. eighteen squares of 8 points, each with an `sc` of its own.
pub fn noted_pdf() -> Vec<u8> {
    let space = format!(
        "/ColorSpace << /S {} >>",
        separation("Spot", [0.0, 1.0, 0.0, 0.0])
    );
    let page = |content: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << {space} \
             /XObject << /F 11 0 R /L 12 0 R /P 13 0 R >> >> /Contents {content} 0 R >>"
        )
        .into_bytes()
    };
    let form = |bounds: &str, content: &[u8]| {
        let dict =
            format!("/Type /XObject /Subtype /Form /BBox [{bounds}] /Resources << {space} >>");
        stream(&dict, content)
    };
    let squares: String = (0..18)
        .map(|at| {
            let [x, y] = [20 + 24 * (at % 6), 20 + 24 * (at / 6)];
            format!("/S cs 1 sc {x} {y} 8 8 re f ")
        })
        .collect();
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".to_vec(),
        page(7),
        page(8),
        page(9),
        page(10),
        stream(
            "",
            b"/S cs 1 sc 20 20 30 30 re f 60 20 30 30 re f /S cs 1 sc 100 20 30 30 re f /F Do",
        ),
        stream(
            "",
            b"q 1 0 0 1 60 100 cm /L Do Q q 1 0 0 1 30 30 cm /P Do Q",
        ),
        stream("", b"q 1 0 0 1 60 100 cm /L Do Q"),
        stream("", squares.as_bytes()),
        form("0 0 200 200", b"/S cs 1 sc 140 20 30 30 re f"),
        form("0 0 80 0", b"0 0 80 10 re f"),
        form("0 0 0 0", b"0 0 10 10 re f"),
    ];
    assemble(&objects, "")
}

///
///
///
/// 1. an image of 2 × 2 gray samples under the filter `/BrotliDecode`, at `[50 10 90 50]`:
///    left out by
///    the engine's new reason.
///
/// 2. a print `Link` annotation without `/AP` at `[10 10 90 40]`, a `/Border` of six items:
///    its own appearance, which the
///    engine does not draw yet.
///
pub fn unmodeled_pdf() -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /XObject << /Im 7 0 \
R >> >> /Contents 5 0 R >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 6 0 R \
/Annots [8 0 R] >>"
            .to_vec(),
        stream(
            "",
            b"0 0 0 1 k 10 70 80 20 re f q 40 0 0 40 50 10 cm /Im Do Q",
        ),
        stream("", b"0 0 0 1 k 10 70 80 20 re f"),
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /BrotliDecode",
            b"\x10\x80\xc0\xff",
        ),
        b"<< /Type /Annot /Subtype /Link /Rect [10 10 90 40] /F 4 /Border [0 0 1 [3] 0 0] >>"
            .to_vec(),
    ];
    assemble(&objects, "")
}

/// One page of 800 × 800 points in an isolated DeviceCMYK page group, whose objects each run from
/// its top to its bottom, so across every seam of horizontal strips: an axial
/// shading; the Separations "Seam One" and "Seam Two" and a process fill, one over the other,
/// overprinting at `/OPM 1`; a form of an isolated group under `/Multiply` and `/ca`, with a fill
/// under `/Screen` in it; a fill under a luminosity soft mask made of a shading; a slanted CMYK
/// image.
pub fn crossing_pdf() -> Vec<u8> {
    const SHADES: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0.1 0.9 0] \
                          /C1 [0.9 0.8 0 0.3] /N 1.3 >>";
    let resources = format!(
        "<< /ColorSpace << /One {} /Two {} >> \
         /Shading << /Axial << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 300 800] \
         /Extend [true true] /Function {SHADES} >> >> \
         /ExtGState << /Over << /OP true /op true /OPM 1 >> /Group << /ca 0.6 /BM /Multiply >> \
         /Mask << /SMask << /S /Luminosity /G 6 0 R /BC [0.2] >> >> >> \
         /XObject << /Form 5 0 R /Image 7 0 R >> >>",
        separation("Seam#20One", [0.0, 0.8, 0.6, 0.0]),
        separation("Seam#20Two", [0.7, 0.0, 0.2, 0.1]),
    );
    let page = b"q /Axial sh Q \
        q /Over gs /One cs 0.7 scn 60 0 300 800 re f /Two cs 0.4 scn 160 0 120 800 re f \
        0 0.5 0 0 k 220 0 200 800 re f Q \
        q /Group gs /Form Do Q \
        q /Mask gs 0.3 0 0.9 0 k 560 0 160 800 re f Q \
        q 120 0 200 800 440 0 cm /Image Do Q";
    let form = b"0.8 0 0 0 k 330 0 260 800 re f \
        q /Inner gs 0 0.9 1 0 k 380 0 700 800 re f Q";
    let sample = |index: u32| (index.wrapping_mul(2_654_435_761) >> 24) as u8;
    let samples: Vec<u8> = (0..40 * 160 * 4).map(sample).collect();
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 800 800] /Contents 4 0 R \
             /Group << /S /Transparency /CS /DeviceCMYK /I true >> /Resources {resources} >>"
        )
        .into_bytes(),
        stream("", page),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 800 800] \
             /Group << /S /Transparency /I true >> \
             /Resources << /ExtGState << /Inner << /ca 0.4 /BM /Screen >> >> >>",
            form,
        ),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 800 800] \
             /Group << /S /Transparency /CS /DeviceGray >> \
             /Resources << /Shading << /Ramp << /ShadingType 2 /ColorSpace /DeviceGray \
             /Coords [0 0 100 800] /Extend [true true] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> >> >>",
            b"/Ramp sh",
        ),
        stream(
            "/Type /XObject /Subtype /Image /Width 40 /Height 160 /ColorSpace /DeviceCMYK \
             /BitsPerComponent 8",
            &samples,
        ),
    ];
    assemble(&objects, "")
}

/// One page of the MediaBox `media`, a CropBox `[0 0 0.0000001 0.0000001]` and `/UserUnit
/// 1e10`: the crop shows as 1000 × 1000 points, within the engine's page limits.
fn media_pdf(media: &str) -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{media}] \
             /CropBox [0 0 0.0000001 0.0000001] /UserUnit 10000000000 /Resources << >> >>"
        )
        .into_bytes(),
    ];
    assemble(&objects, "")
}

/// One page, MediaBox `[0 0 300 200]`, CropBox `[20 30 280 180]`, `/Rotate 90`, nothing painted.
///
pub fn crop_rotated_pdf() -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /CropBox [20 30 280 180] \
          /Rotate 90 /Resources << >> >>"
            .to_vec(),
    ];
    assemble(&objects, "")
}

/// A number of `digits` digits, 9 then zeros, as a real (PDF numbers have no exponent, ISO
/// 32000-2:2020, 7.3.3; the engine takes no integer past i64).
fn nines(digits: usize) -> String {
    format!("9{}.0", "0".repeat(digits.saturating_sub(1)))
}

/// [`media_pdf`] with the MediaBox `[0 0 9e300 9e300]`: each number finite, the media's shown
/// corners (9e310 points) past `f64`'s range.
pub fn huge_media_pdf() -> Vec<u8> {
    let far = nines(301);
    media_pdf(&format!("0 0 {far} {far}"))
}

/// [`media_pdf`] with the MediaBox `[-9e297 -9e297 9e297 9e297]`: the shown corners (±9e307
/// points) are finite, the width between them (1.8e308) past `f64`'s range.
pub fn wide_media_pdf() -> Vec<u8> {
    let far = nines(298);
    media_pdf(&format!("-{far} -{far} {far} {far}"))
}

/// A Separation color space of the PDF name `name` (its `#xx` escapes as written) over
/// DeviceCMYK, whose tint 1 is `cmyk` (a type 2 function, ISO 32000-2:2020, 7.10.3, 8.6.6.4).
pub fn separation(name: &str, cmyk: [f32; 4]) -> String {
    let [c, m, y, k] = cmyk;
    format!(
        "[/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] \
         /C1 [{c} {m} {y} {k}] /N 1 >>]"
    )
}

/// A PDF of pages `width × height` points, each page its resources and its content.
pub fn pages_pdf(width: f32, height: f32, pages: &[(String, Vec<u8>)]) -> Vec<u8> {
    let boxes = format!("/MediaBox [0 0 {width} {height}]");
    let pages: Vec<_> = (pages.iter())
        .map(|(resources, content)| (boxes.clone(), resources.clone(), content.clone()))
        .collect();
    boxed_pages_pdf(&pages)
}

/// A PDF of pages, each its boxes as entries of the page, its resources and its content.
pub fn boxed_pages_pdf(pages: &[(String, String, Vec<u8>)]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len())
        .map(|index| format!("{} 0 R", 3 + 2 * index))
        .collect();
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        )
        .into_bytes(),
    ];
    for (index, (boxes, resources, content)) in pages.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R {boxes} \
                 /Resources {resources} /Contents {} 0 R >>",
                4 + 2 * index
            )
            .into_bytes(),
        );
        objects.push(stream("", content));
    }
    assemble(&objects, "")
}










pub fn comments_pdf() -> Vec<u8> {
    let page = |annots: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Resources << >> \
             /Contents 6 0 R /Annots {annots} >>"
        )
    };
    let refs = |numbers: &[usize]| {
        let refs: Vec<String> = numbers.iter().map(|n| format!("{n} 0 R")).collect();
        page(&format!("[{}]", refs.join(" ")))
    };
    let mut objects = vec![b"null".to_vec(); 36];
    let mut set = |number: usize, body: &str| {
        if let Some(slot) = objects.get_mut(number - 1) {
            *slot = body.as_bytes().to_vec();
        }
    };
    set(1, "<< /Type /Catalog /Pages 2 0 R >>");
    set(2, "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>");
    set(
        3,
        &refs(&[10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 99, 21, 22, 23]),
    );
    set(4, &refs(&[30, 31, 32, 33, 34, 35, 36]));
    set(5, &page("7"));
    let state = |to: usize, who: &str, state: &str, date: &str| {
        format!(
            "<< /Type /Annot /Subtype /Text /Rect [0 0 24 24] /F 30 /IRT {to} 0 R /T ({who}) \
             /StateModel (Review) /State ({state}) /Contents ({state} set by {who}) /M ({date}) >>"
        )
    };
    let annot = |body: &str| format!("<< /Type /Annot {body} >>");
    for (number, body) in [
        (
            10,
            annot(
                "/Subtype /Text /Rect [20 240 40 260] /F 28 /T (Anna) /NM (note-1) \
                 /Contents (The red is too dark.) /M (D:20260106091300+01'00')",
            ),
        ),
        (
            11,
            annot(
                "/Subtype /Text /Rect [20 240 44 264] /F 28 /T (Boris) /IRT 10 0 R /NM (reply-1) \
                 /Contents (Which red?) /CreationDate (D:20260106101500Z)",
            ),
        ),
        (
            12,
            annot(
                "/Subtype /Text /Rect [20 240 44 264] /F 28 /T (Anna) /IRT 11 0 R /RT /R \
                 /Contents (The one of the logo.)",
            ),
        ),
        (13, state(10, "Anna", "Accepted", "D:20260108120000Z")),
        (14, state(13, "Boris", "Rejected", "D:20260107120000Z")),
        (15, state(11, "Carl", "Completed", "D:20260107120000Z")),
        (
            16,
            annot("/Subtype /Popup /Rect [200 200 300 260] /Parent 10 0 R /Open true"),
        ),
        (
            17,
            annot(
                "/Subtype /Caret /Rect [100 200 110 210] /T (Boris) \
                 /Contents <FEFF043D043E0432044B0439000D0074006500780074>",
            ),
        ),
        (
            18,
            annot(
                "/Subtype /StrikeOut /Rect [100 212 60 198] /F 4 /IRT 17 0 R /RT /Group \
                 /T (Nobody) /Contents (Not shown)",
            ),
        ),
        (19, state(18, "Anna", "Cancelled", "D:20260107120000Z")),
        (
            21,
            annot("/Subtype /Highlight /Rect [150 100 250 120] /T (Anna)"),
        ),
        (
            22,
            annot("/Subtype /Square /Rect [10 10 20 20] /F 6 /Contents (Hidden)"),
        ),
        (
            23,
            annot("/Subtype /Square /Rect [300 40 380 90] /F 36 /Contents (On paper alone)"),
        ),
        (
            30,
            annot(
                "/Subtype /FileAttachment /Rect [20 260 34 280] /T (Carl) /Contents (See the file) \
                 /FS << /Type /Filespec /F (old.docx) /UF (fixes.docx) >>",
            ),
        ),
        (
            31,
            annot("/Subtype /Circle /Rect [100 200 150 250] /IRT 32 0 R /Contents (First)"),
        ),
        (
            32,
            annot("/Subtype /Circle /Rect [160 200 210 250] /IRT 31 0 R /Contents (Second)"),
        ),
        (
            33,
            annot("/Subtype /Text /Rect [300 200 320 220] /IRT 10 0 R /Contents (Of page 1)"),
        ),
        (
            34,
            annot("/Subtype /Square /Rect [50 50 1000000000 100] /Contents (Far)"),
        ),
        (
            35,
            annot("/Subtype /Stamp /Rect [1000 1000 1100 1050] /F 4 /Subj (Approved)"),
        ),
        (
            36,
            annot("/Subtype /Link /Rect [10 10 50 20] /F 4 /Contents (No comment)"),
        ),
    ] {
        set(number, &body);
    }
    let content = stream(
        "",
        b"1 0 0 0 k 60 60 120 80 re f 0 0 0 1 k 200 150 100 40 re f",
    );
    if let Some(slot) = objects.get_mut(5) {
        *slot = content;
    }
    assemble(&objects, "")
}

/// The forms of [`review`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewForm {
    Pdf,
    Fdf,
    Xfdf,
}

/// How an XFDF file holds the text of a [`ReviewRow`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewText {
    #[default]
    Contents,
    /// `contents-richtext`, a paragraph a line.
    Rich,
    /// `contents-richtext` without an element in it.
    Words,
}

/// An annotation of [`review`]; an empty text leaves its entry out.
#[derive(Clone, Debug, Default)]
pub struct ReviewRow {
    /// 0 the first.
    pub page: Option<i64>,
    /// `/Subtype`.
    pub kind: &'static str,
    pub rect: [f64; 4],
    /// `/F`.
    pub flags: u16,
    pub name: String,
    pub author: String,
    pub date: String,
    pub text: String,
    pub style: ReviewText,
    pub subject: String,
    pub file: String,
    /// The name of the parent; `#3` is row 3 by its reference, which an XFDF file cannot say.
    pub parent: String,
    pub group: bool,
    /// Of the model `Review`; empty for a comment.
    pub state: &'static str,
}

impl ReviewRow {
    /// A comment of the first page, printed.
    pub fn new(kind: &'static str, name: &str, author: &str, text: &str) -> ReviewRow {
        ReviewRow {
            page: Some(0),
            kind,
            rect: [20.0, 240.0, 40.0, 260.0],
            flags: 4,
            name: name.to_owned(),
            author: author.to_owned(),
            text: text.to_owned(),
            ..ReviewRow::default()
        }
    }

    /// The same as an answer to `parent`.
    pub fn to(self, parent: &str) -> ReviewRow {
        ReviewRow {
            parent: parent.to_owned(),
            ..self
        }
    }

    /// The status `state` that `author` gives to `parent`.
    pub fn status(name: &str, author: &str, state: &'static str, parent: &str) -> ReviewRow {
        ReviewRow {
            flags: 30,
            state,
            ..ReviewRow::new("Text", name, author, "").to(parent)
        }
    }
}

/// The annotations `rows` as a PDF of three pages of 400 × 300 points, as an FDF or as an XFDF file
/// beside it, so that the forms cannot drift apart. `ids`: the two parts of the PDF's `/ID` in
/// hexadecimal digits. The FDF begins with an object that does not parse, has every other annotation
/// direct and two streams between the rest: one with a true `/Length`, whose data ends a stream and
/// takes the first row's number for a null, and one with a wrong `/Length`. The XFDF writes "あ" as a number, a text from its first "<" on as CDATA, and leaves
/// `&nbsp;`, which nothing defines, as it is.
pub fn review(form: ReviewForm, rows: &[ReviewRow], ids: Option<[&str; 2]>) -> Vec<u8> {
    match form {
        ReviewForm::Pdf => review_pdf(rows, ids),
        ReviewForm::Fdf => review_fdf(rows, ids),
        ReviewForm::Xfdf => review_xfdf(rows, ids).into_bytes(),
    }
}

/// A text string: in PDFDocEncoding, else in UTF-16BE.
fn review_string(text: &str) -> String {
    if !text.is_ascii() {
        let units: String = text
            .encode_utf16()
            .map(|unit| format!("{unit:04X}"))
            .collect();
        return format!("<FEFF{units}>");
    }
    let mut out = String::from("(");
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out + ")"
}

fn review_dict(row: &ReviewRow, parent: Option<String>, page: bool) -> String {
    let [left, bottom, right, top] = row.rect;
    let mut out = format!(
        "<< /Type /Annot /Subtype /{} /Rect [{left} {bottom} {right} {top}] /F {}",
        row.kind, row.flags
    );
    if let Some(number) = row.page.filter(|_| page) {
        out.push_str(&format!(" /Page {number}"));
    }
    for (key, text) in [
        ("NM", &row.name),
        ("T", &row.author),
        ("M", &row.date),
        ("Contents", &row.text),
        ("Subj", &row.subject),
        ("FS", &row.file),
    ] {
        if !text.is_empty() {
            out.push_str(&format!(" /{key} {}", review_string(text)));
        }
    }
    if let Some(parent) = parent {
        out.push_str(&format!(" /IRT {parent}"));
    }
    if row.group {
        out.push_str(" /RT /Group");
    }
    if !row.state.is_empty() {
        out.push_str(&format!(" /StateModel (Review) /State ({})", row.state));
    }
    out + " >>"
}

fn review_pdf(rows: &[ReviewRow], ids: Option<[&str; 2]>) -> Vec<u8> {
    const FIRST: usize = 7;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
    ];
    for page in 0..3 {
        let own = rows.iter().enumerate();
        let own = own.filter(|(_, row)| row.page == Some(page));
        let annots: String = own
            .map(|(index, _)| format!("{} 0 R ", FIRST + index))
            .collect();
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Resources << >> \
                 /Contents 6 0 R /Annots [{annots}] >>"
            )
            .into_bytes(),
        );
    }
    objects.push(stream("", b"1 0 0 0 k 60 60 120 80 re f"));
    for row in rows {
        let parent = match row.parent.strip_prefix('#') {
            Some(index) => index.parse().ok(),
            None => rows
                .iter()
                .position(|other| !row.parent.is_empty() && other.name == row.parent),
        };
        let parent = parent.map(|index: usize| format!("{} 0 R", FIRST + index));
        objects.push(review_dict(row, parent, false).into_bytes());
    }
    let ids = ids.map_or_else(String::new, |[a, b]| format!(" /ID [<{a}> <{b}>]"));
    assemble(&objects, &ids)
}

fn review_fdf(rows: &[ReviewRow], ids: Option<[&str; 2]>) -> Vec<u8> {
    const FIRST: usize = 10;
    let of = |parent: &str| parent.strip_prefix('#').map(str::to_owned);
    // Those another one refers to are objects.
    let named: Vec<String> = rows.iter().filter_map(|row| of(&row.parent)).collect();
    let mut annots = String::new();
    let mut objects = String::new();
    for (index, row) in rows.iter().enumerate() {
        let parent = match of(&row.parent) {
            Some(to) => Some(format!("{} 0 R", FIRST + to.parse::<usize>().unwrap_or(0))),
            None => (!row.parent.is_empty()).then(|| review_string(&row.parent)),
        };
        let dict = review_dict(row, parent, true);
        if index % 2 == 0 || named.contains(&index.to_string()) {
            annots.push_str(&format!("{} 0 R\n", FIRST + index));
            objects.push_str(&format!("{} 0 obj\n{dict}\nendobj\n", FIRST + index));
        } else {
            annots.push_str(&dict);
            annots.push('\n');
        }
        let data = match index {
            0 => format!("\nendstream\nendobj\n{FIRST} 0 obj null endobj\n"),
            2 => "8 0 obj << /FDF << >> >> endobj (".to_owned(),
            _ => continue,
        };
        let length = if index == 0 { data.len() } else { 3 };
        objects.push_str(&format!(
            "{} 0 obj\n<< /Length {length} >>\nstream\n{data}\nendstream\nendobj\n",
            2 + index
        ));
    }
    let ids = ids.map_or_else(String::new, |[a, b]| format!("/ID [<{a}> <{b}>] "));
    format!(
        "%FDF-1.2\n1 0 obj\n<< /Wrong ) >>\nendobj\n\
         5 0 obj\n<< /FDF << {ids}/Annots [{annots}] >> >>\nendobj\n{objects}\
         trailer\n<< /Root 5 0 R >>\n%%EOF\n"
    )
    .into_bytes()
}

/// Escaped for an attribute or a text of XML.
fn review_escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace("&amp;nbsp;", "&nbsp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('あ', "&#x3042;")
}

fn review_xfdf(rows: &[ReviewRow], ids: Option<[&str; 2]>) -> String {
    const FLAGS: [&str; 9] = [
        "invisible",
        "hidden",
        "print",
        "nozoom",
        "norotate",
        "noview",
        "readonly",
        "locked",
        "togglenoview",
    ];
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xfdf xml:space=\"preserve\">\n<annots>\n",
    );
    for row in rows {
        let element = row.kind.to_ascii_lowercase();
        let [left, bottom, right, top] = row.rect;
        let flags: Vec<&str> = (FLAGS.iter().enumerate())
            .filter(|(bit, _)| row.flags & (1 << bit) != 0)
            .map(|(_, flag)| *flag)
            .collect();
        out.push_str(&format!(
            "<{element} rect=\"{left},{bottom},{right},{top}\" flags=\"{}\"",
            flags.join(",")
        ));
        if let Some(page) = row.page {
            out.push_str(&format!(" page=\"{page}\""));
        }
        let parent = if row.parent.starts_with('#') {
            ""
        } else {
            &row.parent
        };
        let (group, model) = (
            if row.group { "group" } else { "" },
            if row.state.is_empty() { "" } else { "Review" },
        );
        for (name, value) in [
            ("name", row.name.as_str()),
            ("title", &row.author),
            ("date", &row.date),
            ("subject", &row.subject),
            ("file", &row.file),
            ("inreplyto", parent),
            ("replyType", group),
            ("state", row.state),
            ("statemodel", model),
        ] {
            if !value.is_empty() {
                out.push_str(&format!(" {name}=\"{}\"", review_escaped(value)));
            }
        }
        out.push_str(">\n");
        if !row.text.is_empty() {
            out.push_str(&match row.style {
                ReviewText::Contents => {
                    let (plain, rest) = row
                        .text
                        .split_at(row.text.find('<').unwrap_or(row.text.len()));
                    let rest = match rest {
                        "" => String::new(),
                        rest => format!("<![CDATA[{rest}]]>"),
                    };
                    format!("<contents>{}{rest}</contents>\n", review_escaped(plain))
                }
                ReviewText::Rich => {
                    let line = |line| format!("<p><span>{}</span></p>\n", review_escaped(line));
                    let lines: String = row.text.lines().map(line).collect();
                    format!("<contents-richtext>\n<body>\n{lines}</body>\n</contents-richtext>\n")
                }
                ReviewText::Words => {
                    let words = review_escaped(&row.text);
                    format!("<contents-richtext>{words}</contents-richtext>\n")
                }
            });
        }
        out.push_str(&format!("<popup open=\"yes\"/>\n</{element}>\n"));
    }
    out.push_str("</annots>\n<f href=\"another.pdf\"/>\n");
    if let Some([a, b]) = ids {
        out.push_str(&format!("<ids original=\"{a}\" modified=\"{b}\"/>\n"));
    }
    out + "</xfdf>\n"
}

/// The crop box of [`commented_pdf`]'s pages, off the origin: left, bottom, right, top.
pub const COMMENTED_CROP: [f32; 4] = [20.0, 30.0, 260.0, 210.0];

/// Two pages at `/Rotate` `rotate`, cropped to [`COMMENTED_CROP`], of artwork in process inks, the
/// spot ink "Spot", text and an RGB image, none of it transparent, and their comments, which
/// `comments` alone keeps. Page 1: a rectangle that prints and has no appearance, over the edge of
/// the Cyan field; a text for the screen alone, on opaque white over the spot field; a link with a
/// border, no comment. Page 2: a highlight in Multiply over text, and a stamp of an ink of its own,
/// "Stamp", with its text, its frame and its RGB image, over the edge of the tint.
pub fn commented_pdf(rotate: u16, comments: bool) -> Vec<u8> {
    let [left, bottom, right, top] = COMMENTED_CROP;
    let page = |content: usize, annots: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 240] \
             /CropBox [{left} {bottom} {right} {top}] /Rotate {rotate} /Resources << /Font << \
             /F 7 0 R >> /ColorSpace << /S {} >> /XObject << /Im 8 0 R >> >> \
             /Contents {content} 0 R /Annots [{annots}] >>",
            separation("Spot", [0.0, 0.9, 0.7, 0.0]),
        )
        .into_bytes()
    };
    let shown = |refs: &'static str| if comments { refs } else { "" };
    let image = "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(5, &format!("9 0 R {}", shown("10 0 R 11 0 R"))),
        page(6, shown("12 0 R 13 0 R")),
        stream(
            "",
            b"1 0 0 0 k 40 50 80 60 re f /S cs 0.8 scn 140 50 90 60 re f \
              q 40 0 0 40 40 140 cm /Im Do Q \
              0 0 0 1 k BT /F 24 Tf 100 150 Td (Artwork) Tj ET",
        ),
        stream(
            "",
            b"0.4 0.5 0.5 0.2 k 140 50 90 60 re f 0 0 0 1 k \
              BT /F 24 Tf 40 160 Td (Highlighted) Tj ET",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream(
            image,
            &[200, 40, 40, 40, 200, 40, 40, 40, 200, 230, 230, 20],
        ),
        b"<< /Type /Annot /Subtype /Link /Rect [180 140 240 190] /F 4 /Border [0 0 2] \
          /C [0 0 1] >>"
            .to_vec(),
    ];
    if comments {
        let stamp = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 80 40] /Resources << /Font << /B 16 0 R >> \
             /ColorSpace << /T {} >> /XObject << /Im 17 0 R >> >>",
            separation("Stamp", [0.0, 1.0, 0.0, 0.0]),
        );
        objects.extend([
            b"<< /Type /Annot /Subtype /Square /Rect [90 70 150 130] /F 4 /C [1 0 0] \
              /BS << /W 3 >> /T (Anna) /Contents (Move this) >>"
                .to_vec(),
            b"<< /Type /Annot /Subtype /FreeText /Rect [160 60 220 90] /DA (0 g /F 10 Tf) \
              /T (Boris) /Contents (Wrong red) /AP << /N 14 0 R >> >>"
                .to_vec(),
            b"<< /Type /Annot /Subtype /Highlight /Rect [38 154 164 186] /F 4 /C [1 1 0] \
              /QuadPoints [38 186 164 186 38 154 164 154] /AP << /N 15 0 R >> >>"
                .to_vec(),
            b"<< /Type /Annot /Subtype /Stamp /Rect [100 80 180 120] /F 4 /Subj (Approved) \
              /AP << /N 18 0 R >> >>"
                .to_vec(),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 60 30] /Resources << /Font << \
                 /F 7 0 R >> >>",
                b"0 0 0 0 k 0 0 60 30 re f 0 0 0 1 k BT /F 10 Tf 4 10 Td (Wrong red) Tj ET",
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 126 32] /Group << /S /Transparency >> \
                 /Resources << /ExtGState << /G << /BM /Multiply >> >> >>",
                b"/G gs 0 0 1 0 k 0 0 126 32 re f",
            ),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold >>".to_vec(),
            stream(image, &[10, 90, 160, 160, 90, 10, 90, 160, 10, 10, 160, 90]),
            stream(
                &stamp,
                b"/T cs 1 scn /T CS 1 SCN 3 w 2 2 76 36 re S BT /B 14 Tf 24 14 Td (OK) Tj ET \
                  q 12 0 0 12 6 14 cm /Im Do Q",
            ),
        ]);
    }
    assemble(&objects, "")
}

/// One page of 100 × 100 points: `catalog` and `page` are more entries of the two dictionaries, and
/// `objects`, each a dictionary's entries and the bytes of its stream, if it is one, are the
/// objects from 5 on.
pub fn page_pdf(
    catalog: &str,
    page: &str,
    content: &str,
    objects: &[(&str, Option<&[u8]>)],
) -> Vec<u8> {
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R {page} >>")
            .into_bytes(),
        stream("", content.as_bytes()),
    ];
    all.extend(objects.iter().map(|(entries, bytes)| match bytes {
        Some(bytes) => stream(entries, bytes),
        None => format!("<< {entries} >>").into_bytes(),
    }));
    assemble(&all, "")
}

/// The side of a square of [`inks_pdf`]: 15 mm in points.
pub const INKS_SQUARE: f32 = 42.52;

/// The squares of [`inks_pdf`]'s page 1, each `(ink, x, y)` of its bottom left corner in points
/// (PDF space, y up): Cyan, Magenta, Yellow, Black, "PANTONE 485 C", "Die cut", then a second
/// "PANTONE 485 C" square and the Cyan square overprinting its right half.
pub const INKS_PAGE_1: [(&str, f32, f32); 8] = [
    ("Cyan", 10.0, 145.9),
    ("Magenta", 62.0, 145.9),
    ("Yellow", 114.0, 145.9),
    ("Black", 166.0, 145.9),
    ("PANTONE 485 C", 218.0, 145.9),
    ("Die cut", 10.0, 93.4),
    ("PANTONE 485 C", 62.0, 93.4),
    ("Cyan", 83.26, 93.4),
];







pub fn inks_pdf() -> Vec<u8> {
    let side = INKS_SQUARE;
    let mut page_1 = String::new();
    for (index, (ink, x, y)) in INKS_PAGE_1.iter().enumerate() {
        let paint = match *ink {
            "Cyan" => "1 0 0 0 k",
            "Magenta" => "0 1 0 0 k",
            "Yellow" => "0 0 1 0 k",
            "Black" => "0 0 0 1 k",
            "PANTONE 485 C" => "/P cs 1 scn",
            _ => "/D cs 1 scn",
        };
        if index == INKS_PAGE_1.len() - 1 {
            page_1.push_str("/GS0 gs ");
        }
        page_1.push_str(&format!("{paint} {x} {y} {side} {side} re f\n"));
    }
    let resources_1 = format!(
        "<< /ColorSpace << /P {} /D {} >> /ExtGState << /GS0 << /Type /ExtGState /OP true \
         /op true /OPM 1 >> >> >>",
        separation("PANTONE#20485#20C", [0.0, 0.95, 1.0, 0.0]),
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
    );
    let resources_2 = format!(
        "<< /ColorSpace << /W {} >> >>",
        separation("White", [0.0, 0.0, 0.0, 0.0])
    );
    let page_2 = format!("/W cs 1 scn 10 145.9 {side} {side} re f\n");
    pages_pdf(
        283.46,
        198.43,
        &[
            (resources_1, page_1.into_bytes()),
            (resources_2, page_2.into_bytes()),
            ("<< >>".to_string(), Vec::new()),
        ],
    )
}

/// A code of [`codes_pdf`]: its content, the ink that carries it, whether its bars are left open
/// in that ink, the lower left corner in mm of the page's own space, the module and the height of
/// the bars in mm (of a matrix code the height is 0, for its rows give it).
pub struct CodeDrawn {
    pub text: &'static str,
    pub ink: &'static str,
    pub gaps: bool,
    pub at: [f32; 2],
    pub module: f32,
    pub height: f32,
    /// The kind of its row in `ifpdf-view-barcodes/testdata/codes.txt` (`qr`, `gs1-dm`, ...);
    /// empty: the first row of its content, linear or, with no height, of cells ending in `dm`;
    /// `pharmacode`: a Pharmacode of its value, by [`CodeDrawn::shapes`].
    pub kind: &'static str,
    /// Degrees counterclockwise in the page's own space, about `at`.
    pub turn: f32,
}

const fn drawn(
    text: &'static str,
    (ink, gaps): (&'static str, bool),
    at: [f32; 2],
    module: f32,
    height: f32,
) -> CodeDrawn {
    CodeDrawn {
        text,
        ink,
        gaps,
        at,
        module,
        height,
        kind: "",
        turn: 0.0,
    }
}

/// The codes of [`codes_pdf`]: two with a wrong check digit, the last too thin for 300 ppi.
pub const CODES: [CodeDrawn; 7] = [
    drawn("4006381333931", ("Black", false), [10.0, 115.0], 0.33, 23.0),
    drawn("LOT-12345", ("Label Blue", false), [52.0, 115.0], 0.3, 15.0),
    drawn("40063812", ("Cyan", true), [12.0, 87.0], 0.33, 18.5),
    CodeDrawn {
        kind: "gs1-dm",
        ..drawn(
            "0104006381333931310300125010LOT-7\u{1d}17270331",
            ("Black", false),
            [60.0, 88.0],
            0.5,
            0.0,
        )
    },
    drawn("4006381333937", ("Black", false), [10.0, 60.0], 0.33, 23.0),
    drawn("4006381333937", ("Black", false), [55.0, 60.0], 0.33, 23.0),
    drawn(
        "0123456789ABCDEFGHIJ",
        ("Black", false),
        [10.0, 35.0],
        0.17,
        10.0,
    ),
];

impl CodeDrawn {
    /// A code of `kind`'s row, turned by `turn` degrees counterclockwise about `at`.
    pub const fn of(
        text: &'static str,
        kind: &'static str,
        at: [f32; 2],
        (module, height): (f32, f32),
        turn: f32,
    ) -> CodeDrawn {
        CodeDrawn {
            kind,
            turn,
            ..drawn(text, ("Black", false), at, module, height)
        }
    }

    /// Its corners in mm of the page's own space, from its own lower left one, as drawn: upward
    /// side first, then on clockwise as its upright rectangle.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [width, height] = self.shapes().1;
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let [x, y] = self.at;
        [[0.0, 0.0], [0.0, height], [width, height], [width, 0.0]]
            .map(|[u, v]| [x + u * cos - v * sin, y + u * sin + v * cos])
    }

    /// The shapes of the code and its sides, mm, its lower left corner at 0: the modules are
    /// those of `ifpdf-view-barcodes/testdata/codes.txt`, where one Code 128 has a wrong check
    /// character.
    ///
    ///
    ///
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn shapes(&self) -> (Vec<[f32; 4]>, [f32; 2]) {
        if self.kind == "pharmacode" {
            let mut bars = Vec::new();
            let mut left: u32 = self.text.parse().unwrap();
            while left > 0 {
                let even = left.is_multiple_of(2);
                bars.push(if even { 3.0 } else { 1.0 } * self.module);
                left = (left - if even { 2 } else { 1 }) / 2;
            }
            let mut shapes = Vec::new();
            let mut at = 0.0;
            for width in bars.into_iter().rev() {
                shapes.push([at, 0.0, width, self.height]);
                at += width + 2.0 * self.module;
            }
            return (shapes, [at - 2.0 * self.module, self.height]);
        }
        let text: String = (self.text.bytes())
            .map(|byte| match byte {
                0x21..=0x7e if byte != b'%' => char::from(byte).to_string(),
                byte => format!("%{byte:02X}"),
            })
            .collect();
        let modules = include_str!("../../ifpdf-view-barcodes/testdata/codes.txt")
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .find(|line| {
                let kind = line.first().copied().unwrap_or_default();
                let of = line.get(1) == Some(&text.as_str()) && line[3] != "100>95";
                match self.kind {
                    "" => of && kind.ends_with("dm") == (self.height == 0.0),
                    named => of && kind == named,
                }
            })
            .unwrap()[4];
        let mut shapes = Vec::new();
        if self.height > 0.0 {
            let mut at = 0.0;
            for (index, element) in modules.chars().enumerate() {
                let width = match element {
                    'n' => 1.0,
                    'w' => 2.5,
                    digit => digit.to_digit(10).unwrap() as f32,
                } * self.module;
                if index % 2 == 0 {
                    shapes.push([at, 0.0, width, self.height]);
                }
                at += width;
            }
            return (shapes, [at, self.height]);
        }
        let rows: Vec<&str> = modules.split('/').collect();
        let side = |cells: usize| cells as f32 * self.module;
        for (y, row) in rows.iter().rev().enumerate() {
            let dark = row.char_indices().filter(|(_, cell)| *cell == '1');
            shapes.extend(dark.map(|(x, _)| [side(x), side(y), self.module, self.module]));
        }
        (shapes, [side(rows[0].len()), side(rows.len())])
    }

    /// Where it stands on the page in mm of the page's own space: left, bottom, right, top.
    pub fn rect(&self) -> [f32; 4] {
        let ([x, y], (_, [width, height])) = (self.at, self.shapes());
        [x, y, x + width, y + height]
    }
}

/// The codes of [`CODES`] on a page of 100 × 140 mm, shown on its side (`/Rotate` 90), its unit
/// 1/36 inch (`/UserUnit` 2): vector codes as another program's writers made their modules, in
/// Black, in the spot "Label Blue" and left open in a field of Cyan.
///
pub fn codes_pdf() -> Vec<u8> {
    codes_page_pdf(&CODES, [100.0, 140.0], (2.0, "/Rotate 90 /UserUnit 2"))
}

/// The codes of [`pharmacodes_pdf`], each turned
/// counterclockwise in the page's own space and seen a quarter turn less clockwise on the page as
/// shown: 25 at 90° (seen upright), 25 at 0° (seen at 90°, a half turn from 270°), 100 000 at 60°
/// (seen at 30°), all of the guide's standard size and 8 mm high, and an EAN-13 at a right angle.
pub const PHARMACODES: [CodeDrawn; 4] = [
    CodeDrawn::of("25", "pharmacode", [30.0, 10.0], (0.5, 8.0), 90.0),
    CodeDrawn::of("25", "pharmacode", [60.0, 10.0], (0.5, 8.0), 0.0),
    CodeDrawn::of("100000", "pharmacode", [60.0, 95.0], (0.5, 8.0), 60.0),
    CodeDrawn::of("4006381333931", "ean13", [10.0, 60.0], (0.33, 15.0), 0.0),
];

/// The codes of [`PHARMACODES`] on a page as [`codes_pdf`]'s: 100 × 140 mm, `/Rotate` 90,
/// `/UserUnit` 2.
pub fn pharmacodes_pdf() -> Vec<u8> {
    codes_page_pdf(
        &PHARMACODES,
        [100.0, 140.0],
        (2.0, "/Rotate 90 /UserUnit 2"),
    )
}

/// The codes `codes` on a page of `sides` in mm, its unit `unit` / 72 inch, with `more` entries of
/// the page that say so: [`codes_pdf`] and the window's pages of many codes.
pub fn codes_page_pdf(codes: &[CodeDrawn], sides: [f32; 2], (unit, more): (f32, &str)) -> Vec<u8> {
    let drawings: Vec<Drawing> = codes.iter().map(Drawing::Filled).collect();
    drawings_page_pdf(&drawings, sides, (unit, more))
}

/// What [`drawings_page_pdf`] paints, in its order.
pub enum Drawing<'a> {
    /// A code by filled rectangles, as [`codes_page_pdf`] draws it.
    Filled(&'a CodeDrawn),
    /// A linear code as a one-row 1-bit image mask, a sample a module, stretched to its width
    /// and height: a sample of 0 paints, 1 leaves the page (ISO 32000-1, 8.9.6.2, the default
    /// `Decode`); the reading of the code so drawn bears it out.
    Masked(&'a CodeDrawn),
    /// A linear code by its bars stroked up their middles, each line as wide as its bar, with
    /// butt ends.
    Stroked(&'a CodeDrawn),
    /// A rectangle of an ink, in mm of the page's own space: left, bottom, right, top.
    Block(&'static str, [f32; 4]),
}

/// The paint of `ink`, filling or stroking: "Black" and "Cyan" in DeviceCMYK, "Red" the process
/// red `0 1 1 0`, "Guide" a spot ink colored cyan, any other the spot "Label Blue".
fn paint(ink: &str, stroke: bool) -> String {
    let (color, space) = match ink {
        "Black" => ("0 0 0 1 k", ""),
        "Cyan" => ("1 0 0 0 k", ""),
        "Red" => ("0 1 1 0 k", ""),
        "Guide" => ("1 scn", "/G cs "),
        _ => ("1 scn", "/S cs "),
    };
    let paint = format!("{space}{color}");
    match stroke {
        true => paint
            .replace(" cs", " CS")
            .replace(" scn", " SCN")
            .replace(" k", " K"),
        false => paint,
    }
}

/// The drawings `drawings` on a page as [`codes_page_pdf`]'s; the spot "Guide" in the page's
/// resources only where a drawing uses it.
pub fn drawings_page_pdf(
    drawings: &[Drawing],
    sides: [f32; 2],
    (unit, more): (f32, &str),
) -> Vec<u8> {
    let unit = mm(1.0) / unit;
    let mut content = format!("{unit} 0 0 {unit} 0 0 cm\n");
    let mut guide = false;
    for drawing in drawings {
        let code = match drawing {
            Drawing::Block(ink, [left, bottom, right, top]) => {
                guide |= *ink == "Guide";
                let (width, height) = (right - left, top - bottom);
                let paint = paint(ink, false);
                content.push_str(&format!("{paint}\n{left} {bottom} {width} {height} re f\n"));
                continue;
            }
            Drawing::Filled(code) | Drawing::Masked(code) | Drawing::Stroked(code) => code,
        };
        guide |= code.ink == "Guide";
        content.push_str(&format!("{}\n", paint(code.ink, false)));
        if code.gaps {
            let [left, bottom, right, top] = code.rect();
            let (width, height) = (right - left + 10.0, top - bottom + 6.0);
            let (x, y) = (left - 5.0, bottom - 3.0);
            content.push_str(&format!("{x} {y} {width} {height} re f\n0 0 0 0 k\n"));
        }
        let (sin, cos) = code.turn.to_radians().sin_cos();
        let [x, y] = code.at;
        content.push_str(&format!("q {cos} {sin} {} {cos} {x} {y} cm\n", -sin));
        let (bars, [width, height]) = code.shapes();
        match drawing {
            Drawing::Masked(_) => {
                let samples = (width / code.module).round() as usize;
                let mut row = vec![0xffu8; samples.div_ceil(8)];
                for [x, _, wide, _] in &bars {
                    let first = (x / code.module).round() as usize;
                    let count = (wide / code.module).round() as usize;
                    for at in first..first + count {
                        if let Some(byte) = row.get_mut(at / 8) {
                            *byte &= !(0x80 >> (at % 8));
                        }
                    }
                }
                let hex: String = row.iter().map(|byte| format!("{byte:02X}")).collect();
                content.push_str(&format!(
                    "{width} 0 0 {height} 0 0 cm\nBI /IM true /W {samples} /H 1 /BPC 1 /F /AHx ID \
                     {hex}> EI\n"
                ));
            }
            Drawing::Stroked(_) => {
                content.push_str(&format!("{} 0 J\n", paint(code.ink, true)));
                for [x, y, wide, high] in bars {
                    let middle = x + wide / 2.0;
                    let top = y + high;
                    content.push_str(&format!("{wide} w {middle} {y} m {middle} {top} l S\n"));
                }
            }
            _ => {
                for [x, y, width, height] in bars {
                    content.push_str(&format!("{x} {y} {width} {height} re\n"));
                }
                content.push_str("f ");
            }
        }
        content.push_str("Q\n");
    }
    let [width, height] = sides.map(|side| side * unit);
    let boxes = format!("/MediaBox [0 0 {width} {height}] {more}");
    let mut spaces = format!("/S {}", separation("Label#20Blue", [1.0, 0.6, 0.0, 0.1]));
    if guide {
        spaces.push_str(&format!(
            " /G {}",
            separation("Guide", [1.0, 0.0, 0.0, 0.0])
        ));
    }
    let resources = format!("<< /ColorSpace << {spaces} >> >>");
    boxed_pages_pdf(&[(boxes, resources, content.into_bytes())])
}

/// The side lengths of [`opaque_pdf`]'s page in points: 100 × 70 mm.
pub const OPAQUE_PAGE: (f32, f32) = (283.46, 198.43);

/// The objects of [`opaque_pdf`] in painting order: each its
/// paint, its tint, whether it overprints (`/OP`, `/op`, `/OPM 1`), and its rectangle in mm from
/// the page's top left, x right and y down: left, top, right, bottom. The knockout Bronze starts
/// at 70.5 pt (24.871 mm), so at 72 ppi pixel column 70 is half Black, half Bronze.
pub const OPAQUE_OBJECTS: [(&str, f32, bool, [f32; 4]); 9] = [
    ("Black", 1.0, false, [10.0, 10.0, 40.0, 40.0]),
    ("Bronze", 1.0, true, [25.0, 25.0, 55.0, 55.0]),
    ("Cyan", 1.0, false, [60.0, 10.0, 80.0, 30.0]),
    ("Yellow", 1.0, true, [70.0, 20.0, 90.0, 40.0]),
    ("Black", 1.0, false, [58.0, 48.0, 95.0, 56.0]),
    ("White", 1.0, true, [60.0, 44.0, 75.0, 62.0]),
    ("White", 0.5, true, [80.0, 44.0, 92.0, 62.0]),
    ("Black", 1.0, false, [10.0, 58.0, 40.0, 68.0]),
    ("Bronze", 1.0, false, [70.5 * 25.4 / 72.0, 58.0, 40.0, 68.0]),
];

/// Points of `mm` millimeters.
pub fn mm(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}




pub fn opaque_pdf() -> Vec<u8> {
    let (_, height) = OPAQUE_PAGE;
    let mut content = String::new();
    for (ink, tint, overprint, [left, top, right, bottom]) in OPAQUE_OBJECTS {
        let paint = match ink {
            "Black" => "0 0 0 1 k".to_string(),
            "Cyan" => "1 0 0 0 k".to_string(),
            "Yellow" => "0 0 1 0 k".to_string(),
            "Bronze" => format!("/B cs {tint} scn"),
            _ => format!("/W cs {tint} scn"),
        };
        let state = if overprint { "/OP1 gs " } else { "" };
        let (x, y) = (mm(left), height - mm(bottom));
        let (w, h) = (mm(right) - mm(left), mm(bottom) - mm(top));
        content.push_str(&format!("q {state}{paint} {x} {y} {w} {h} re f Q\n"));
    }
    let resources = format!(
        "<< /ColorSpace << /B {} /W {} >> /ExtGState << /OP1 << /Type /ExtGState /OP true \
         /op true /OPM 1 >> >> >>",
        separation("Bronze", [0.2, 0.4, 0.8, 0.3]),
        separation("White", [0.0, 0.0, 0.0, 0.0]),
    );
    pages_pdf(
        OPAQUE_PAGE.0,
        OPAQUE_PAGE.1,
        &[(resources, content.into_bytes())],
    )
}

/// The side of [`breaks_pdf`]'s page in mm.
pub const BREAKS_SIDE: f32 = 100.0;

/// The squares of [`breaks_pdf`]: the fills painted on each, one over the other, and whether a
/// printing ink is there weaker than 2 %: bare paper,
/// the examples of the process inks, the spot "S", "Die cut" (not a printing ink) alone, and over
/// a weak Cyan.
pub const BREAKS_SQUARES: [(&[&str], bool); 9] = [
    (&[], false),
    (&["0.01 0 0 0 k"], true),
    (&["0.8 0.01 0 0 k"], true),
    (&["0.01 0.01 0 0 k"], true),
    (&["0.02 0 0 0 k"], false),
    (&["0.3 0.2 0.1 0 k"], false),
    (&["/S cs 0.01 scn"], true),
    (&["/D cs 0.01 scn"], false),
    (&["0.01 0 0 0 k", "/D cs 1 scn"], true),
];

/// The place of a square of [`BREAKS_SQUARES`] in mm from the page's top left: left, top, right,
/// bottom.
pub fn breaks_square(index: usize) -> [f32; 4] {
    let left = 6.0 + 10.0 * index as f32;
    [left, 5.0, left + 8.0, 13.0]
}

/// The triangle of Magenta 20 % of [`breaks_pdf`], every edge slanted: its corners in mm.
pub const BREAKS_TRIANGLE: [[f32; 2]; 3] = [[10.0, 22.0], [80.0, 30.0], [30.0, 55.0]];

/// The fade of [`breaks_pdf`] in mm: Cyan 60 % at the left edge, 0 at the right one.
pub const BREAKS_FADE: [f32; 4] = [20.0, 65.0, 80.0, 85.0];





pub fn breaks_pdf() -> Vec<u8> {
    let side = mm(BREAKS_SIDE);
    let mut content = "/OP1 gs ".to_string();
    for (index, (paints, _)) in BREAKS_SQUARES.iter().enumerate() {
        let [left, top, right, bottom] = breaks_square(index);
        let (x, y) = (mm(left), side - mm(bottom));
        let (w, h) = (mm(right - left), mm(bottom - top));
        for paint in *paints {
            content.push_str(&format!("{paint} {x} {y} {w} {h} re f\n"));
        }
    }
    let [a, b, c] = BREAKS_TRIANGLE.map(|[x, y]| format!("{} {}", mm(x), side - mm(y)));
    content.push_str(&format!("0 0.2 0 0 k {a} m {b} l {c} l h f\n"));
    let [left, top, right, bottom] = BREAKS_FADE;
    let (x, y) = (mm(left), side - mm(bottom));
    let (w, h) = (mm(right - left), mm(bottom - top));
    content.push_str(&format!("q {x} {y} {w} {h} re W n /F sh Q\n"));
    let resources = format!(
        "<< /ColorSpace << /S {} /D {} >> /ExtGState << /OP1 << /Type /ExtGState /OP true \
         /op true /OPM 1 >> >> /Shading << /F << /ShadingType 2 /ColorSpace /DeviceCMYK \
         /Coords [{x} 0 {} 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0.6 0 0 0] \
         /C1 [0 0 0 0] /N 1 >> >> >> >>",
        separation("S", [0.0, 0.5, 1.0, 0.0]),
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
        mm(right),
    );
    pages_pdf(side, side, &[(resources, content.into_bytes())])
}

/// The side of [`filtered_pdf`]'s pages in points.
pub const FILTERED_SIDE: f32 = 100.0;

/// The place of [`filtered_pdf`]'s image in points from the page's top left: left, top, right,
/// bottom; each of its four columns a quarter of it.
pub const FILTERED_IMAGE: [f32; 4] = [40.0, 40.0, 60.0, 60.0];

/// The Cyan samples of [`filtered_pdf`]'s image column by column, of 255: none, strong, middle,
/// and one under a minimum dot of 2 %.
pub const FILTERED_COLUMNS: [u8; 4] = [0, 204, 77, 3];





pub fn filtered_pdf() -> Vec<u8> {
    let mut samples = String::new();
    for _ in 0..4 {
        for cyan in FILTERED_COLUMNS {
            samples.push_str(&format!("{cyan:02X}000000"));
        }
    }
    let [left, top, right, bottom] = FILTERED_IMAGE;
    let place = format!(
        "{} 0 0 {} {left} {}",
        right - left,
        bottom - top,
        FILTERED_SIDE - bottom
    );
    let page = |key: &str| {
        let content =
            format!("q {place} cm BI /W 4 /H 4 /CS /CMYK /BPC 8 /F /AHx{key} ID {samples}> EI Q\n");
        (String::from("<< >>"), content.into_bytes())
    };
    pages_pdf(FILTERED_SIDE, FILTERED_SIDE, &[page(" /I true"), page("")])
}

/// [`filtered_pdf`]'s image where the plain census does not see the key, two pages of
/// [`FILTERED_SIDE`]: page 1 paints it with `/I true` in a form whose `/OC` is the layer "Off",
/// off in the file; page 2 an image without the key whose `/SMask` has `/Interpolate true`.
pub fn filtered_hidden_pdf() -> Vec<u8> {
    let mut samples = String::new();
    for _ in 0..4 {
        for cyan in FILTERED_COLUMNS {
            samples.push_str(&format!("{cyan:02X}000000"));
        }
    }
    let [left, top, right, bottom] = FILTERED_IMAGE;
    let (width, height, y) = (right - left, bottom - top, FILTERED_SIDE - bottom);
    let place = format!("{width} 0 0 {height} {left} {y} cm");
    let page = |resources: &str, contents: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {FILTERED_SIDE} {FILTERED_SIDE}] \
             /Resources << /XObject << /X {resources} >> >> /Contents {contents} 0 R >>"
        )
        .into_bytes()
    };
    let image = "/Type /XObject /Subtype /Image /Width 4 /Height 4 /BitsPerComponent 8 \
                 /Filter /ASCIIHexDecode";
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R] \
          /D << /OFF [5 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page("6 0 R", 8),
        page("7 0 R", 9),
        b"<< /Type /OCG /Name (Off) >>".to_vec(),
        stream(
            &format!(
                " /Type /XObject /Subtype /Form /BBox [0 0 {FILTERED_SIDE} {FILTERED_SIDE}] \
                 /OC 5 0 R"
            ),
            format!("q {place} BI /W 4 /H 4 /CS /CMYK /BPC 8 /F /AHx /I true ID {samples}> EI Q\n")
                .as_bytes(),
        ),
        stream(
            &format!(" {image} /ColorSpace /DeviceCMYK /SMask 10 0 R"),
            format!("{samples}>").as_bytes(),
        ),
        stream("", b"/X Do\n"),
        stream("", format!("q {place} /X Do Q\n").as_bytes()),
        stream(
            &format!(" {image} /ColorSpace /DeviceGray /Interpolate true"),
            format!("{}>", "00FF".repeat(8)).as_bytes(),
        ),
    ];
    assemble(&objects, "")
}

/// The side of [`register_pdf`]'s page in mm; its places after it in mm from the page's top left.
pub const REGISTER_SIDE: f32 = 40.0;

/// The point all six thin crosses of [`register_pdf`] stand at, and the half of their arms.
pub const REGISTER_CROSS: [f32; 2] = [8.0, 30.0];
pub const REGISTER_ARM: f32 = 3.0;

/// The ground of Black, its hole, and the Yellow square led 0.25 mm under it on every side: left,
/// top, right, bottom.
pub const REGISTER_GROUND: [f32; 4] = [2.0, 3.01, 38.0, 17.0];
pub const REGISTER_HOLE: [f32; 4] = [17.0, 7.0, 23.0, 13.0];
pub const REGISTER_SQUARE: [f32; 4] = [16.75, 6.75, 23.25, 13.25];

/// The spot "W" over a patch of Cyan of the same size.
pub const REGISTER_PATCH: [f32; 4] = [24.0, 22.0, 34.0, 32.0];

/// The inks of the crosses of [`register_pdf`], in the order they are painted.
pub const REGISTER_INKS: [&str; 6] = ["Cyan", "Magenta", "Yellow", "Black", "S", "Die cut"];






pub fn register_pdf() -> Vec<u8> {
    let side = mm(REGISTER_SIDE);
    let re = |[left, top, right, bottom]: [f32; 4]| {
        let (x, y) = (mm(left), side - mm(bottom));
        format!("{x} {y} {} {} re", mm(right - left), mm(bottom - top))
    };
    let [x, y] = REGISTER_CROSS;
    let (arm, half) = (REGISTER_ARM, 0.05);
    let cross = [
        re([x - arm, y - half, x + arm, y + half]),
        re([x - half, y - arm, x + half, y + arm]),
    ]
    .join(" ");
    let mut content = "/OP1 gs ".to_string();
    for paint in [
        "1 0 0 0 k",
        "0 1 0 0 k",
        "0 0 1 0 k",
        "0 0 0 1 k",
        "/S cs 1 scn",
        "/D cs 1 scn",
    ] {
        content.push_str(&format!("{paint} {cross} f\n"));
    }
    content.push_str(&format!(
        "0 0 0 1 k {} {} f*\n0 0 1 0 k {} f\n1 0 0 0 k {} f\n/W cs 1 scn {} f\n",
        re(REGISTER_GROUND),
        re(REGISTER_HOLE),
        re(REGISTER_SQUARE),
        re(REGISTER_PATCH),
        re(REGISTER_PATCH),
    ));
    let resources = format!(
        "<< /ColorSpace << /S {} /D {} /W {} >> /ExtGState << /OP1 << /Type /ExtGState \
         /OP true /op true /OPM 1 >> >> >>",
        separation("S", [0.0, 0.5, 1.0, 0.0]),
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
        separation("W", [0.0, 0.1, 0.3, 0.0]),
    );
    pages_pdf(side, side, &[(resources, content.into_bytes())])
}

/// The sides of the first two pages of [`seamless_pdf`] in mm, and the trim box of the first: left,
/// top, right and bottom from the page's top left, as every place of the sample.
pub const SEAMLESS_PAGE: [f32; 2] = [84.6, 64.6];
pub const SEAMLESS_TRIM: [f32; 4] = [12.3, 12.3, 72.3, 52.3];

/// The radius of the quarters of a circle in the corners of the trim box, and their inks: top
/// left, top right, bottom left, bottom right.
pub const SEAMLESS_RADIUS: f32 = 1.5;
pub const SEAMLESS_QUARTERS: [&str; 4] = ["Magenta", "Black", "S", "P"];

/// The two halves of the bar of the spot "Step", the right one 1 mm lower, and the square of
/// Magenta at 1 %, weaker than any dot that prints.
pub const SEAMLESS_STEP: [[f32; 4]; 2] = [[12.3, 32.3, 22.3, 35.3], [62.3, 33.3, 72.3, 36.3]];
pub const SEAMLESS_WEAK: [f32; 4] = [38.0, 18.0, 46.0, 24.0];

/// The sides of the third page and its trim box, whose upper half is Cyan and lower one Magenta.
pub const SEAMLESS_TALL: [f32; 2] = [100.0, 150.5];
pub const SEAMLESS_TALL_TRIM: [f32; 4] = [3.0, 3.0, 97.0, 147.5];







pub fn seamless_pdf() -> Vec<u8> {
    let re = |[left, top, right, bottom]: [f32; 4], height: f32| {
        let (x, y) = (mm(left), mm(height - bottom));
        format!("{x} {y} {} {} re", mm(right - left), mm(bottom - top))
    };
    let boxes = |[width, height]: [f32; 2], trim: Option<[f32; 4]>| {
        let trim = trim.map(|[left, top, right, bottom]| {
            let [x0, y0, x1, y1] = [left, height - bottom, right, height - top].map(mm);
            format!(" /TrimBox [{x0} {y0} {x1} {y1}]")
        });
        let (width, height) = (mm(width), mm(height));
        format!(
            "/MediaBox [0 0 {width} {height}]{}",
            trim.unwrap_or_default()
        )
    };
    let [_, height] = SEAMLESS_PAGE;
    let [left, top, right, bottom] = SEAMLESS_TRIM;
    let place = |rect| re(rect, height);
    let mut content = format!("/OP1 gs 1 0 1 0 k {} f\n", place(SEAMLESS_TRIM));
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    let paints = ["0 1 0 0 k", "0 0 0 1 k", "/S cs 1 scn", "/P cs 1 scn"];
    for ((x, y), paint) in corners.into_iter().zip(paints) {
        // Into the trim box from its corner, in points, y up.
        let inward = [(left + right) / 2.0 - x, y - (top + bottom) / 2.0];
        let [dx, dy] = inward.map(|way| mm(SEAMLESS_RADIUS).copysign(way));
        let (x, y) = (mm(x), mm(height - y));
        // The usual Bezier's handle of a quarter of a circle.
        let (hx, hy) = (dx * 0.552_285, dy * 0.552_285);
        content.push_str(&format!(
            "{paint} {x} {y} m {} {y} l {} {} {} {} {x} {} c h f\n",
            x + dx,
            x + dx,
            y + hy,
            x + hx,
            y + dy,
            y + dy,
        ));
    }
    let [one, two] = SEAMLESS_STEP.map(place);
    let out = place([right, 20.0, right + 4.0, 26.0]);
    content.push_str(&format!(
        "/T cs 1 scn {one} {two} f\n/O cs 1 scn {out} f\n0 0.01 0 0 k {} f\n",
        place(SEAMLESS_WEAK)
    ));
    let resources = format!(
        "<< /ColorSpace << /S {} /P {} /T {} /O {} >> /ExtGState << /OP1 << /Type /ExtGState \
         /OP true /op true /OPM 1 >> >> >>",
        separation("S", [0.0, 0.5, 1.0, 0.0]),
        separation("P", [1.0, 0.5, 0.0, 0.0]),
        separation("Step", [0.0, 1.0, 0.5, 0.0]),
        separation("Out", [0.5, 0.0, 1.0, 0.0]),
    );
    let content = content.into_bytes();
    let [left, top, right, bottom] = SEAMLESS_TALL_TRIM;
    let middle = (top + bottom) / 2.0;
    let half = |rect| re(rect, SEAMLESS_TALL[1]);
    let tall = format!(
        "1 0 0 0 k {} f\n0 1 0 0 k {} f\n",
        half([left, top, right, middle]),
        half([left, middle, right, bottom])
    );
    boxed_pages_pdf(&[
        (
            boxes(SEAMLESS_PAGE, Some(SEAMLESS_TRIM)),
            resources.clone(),
            content.clone(),
        ),
        (boxes(SEAMLESS_PAGE, None), resources, content),
        (
            boxes(SEAMLESS_TALL, Some(SEAMLESS_TALL_TRIM)),
            "<< >>".to_string(),
            tall.into_bytes(),
        ),
    ])
}

/// The page of [`overhang_pdf`] and its trim box in mm: left, top, right and bottom from the
/// page's top left, as every place of the sample.
pub const OVERHANG_PAGE: [f64; 2] = [84.0, 64.0];
pub const OVERHANG_TRIM: [f64; 4] = [12.0, 12.0, 72.0, 52.0];











pub fn overhang_pdf() -> Vec<u8> {
    let pt = |mm: f64| mm * 72.0 / 25.4;
    let [width, height] = OVERHANG_PAGE;
    let [left, top, right, bottom] = OVERHANG_TRIM;
    // A place in mm from the page's top left, in PDF space.
    let at = |x: f64, y: f64| format!("{:.6} {:.6}", pt(x), pt(height - y));
    let rect = |[l, t, r, b]: [f64; 4]| {
        format!(
            "{} m {} l {} l {} l h",
            at(l, t),
            at(r, t),
            at(r, b),
            at(l, b)
        )
    };
    // A half disc of radius `r` on a side at `c`, bulging toward the unit step `d`: two quarters by
    // the usual Bezier handle, closed along the side.
    let half = |[cx, cy]: [f64; 2], r: f64, [dx, dy]: [f64; 2]| {
        let k = 0.552_284_749_830_793_6 * r;
        let (px, py) = (dy, -dx);
        let (s, a, e) = (
            [cx + r * px, cy + r * py],
            [cx + r * dx, cy + r * dy],
            [cx - r * px, cy - r * py],
        );
        format!(
            "{} m {} {} {} c {} {} {} c h",
            at(s[0], s[1]),
            at(s[0] + k * dx, s[1] + k * dy),
            at(a[0] + k * px, a[1] + k * py),
            at(a[0], a[1]),
            at(a[0] - k * px, a[1] - k * py),
            at(e[0] + k * dx, e[1] + k * dy),
            at(e[0], e[1]),
        )
    };
    let (middle, level, quarter) = (
        f64::midpoint(left, right),
        f64::midpoint(top, bottom),
        top + (bottom - top) / 4.0,
    );
    let (across, down) = ([1.0, 0.0], [0.0, 1.0]);
    let cut = [
        half([left, level], 1.5, across),
        half([middle, top], 1.5, down),
        half([left, quarter], 2.5, across),
        rect([left, top, left + 2.0, top + 2.0]),
    ];
    let line = |x: f64| format!("{} m {} l S", at(x, level - 2.0), at(x, level + 2.0));
    let content = format!(
        "/OP1 gs 1 1 0 0 k {} {} f*\n{} f {} f\n/F cs 1 scn {} f\n0 0 1 0 k {} f\n\
         0 0 0 1 k {} f\n/D CS 1 SCN {:.6} w {} {}\n",
        rect(OVERHANG_TRIM),
        cut.join(" "),
        half([right, level], 1.5, across),
        half([middle, bottom], 1.5, down),
        half([right, quarter], 4.0, across),
        rect([right, top, right + 2.0, top + 2.0]),
        rect([left, bottom, left + 2.0, bottom + 2.0]),
        pt(0.2),
        line(left + 0.75),
        line(right + 1.0),
    );
    let resources = format!(
        "<< /ColorSpace << /F {} /D {} >> /ExtGState << /OP1 << /Type /ExtGState /OP true /op \
         true /OPM 1 >> >> >>",
        separation("Far", [0.0, 0.5, 0.0, 0.5]),
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
    );
    let boxes = format!(
        "/MediaBox [0 0 {:.6} {:.6}] /TrimBox [{:.6} {:.6} {:.6} {:.6}]",
        pt(width),
        pt(height),
        pt(left),
        pt(height - bottom),
        pt(right),
        pt(height - top),
    );
    use crate::ink_list::{ATTRIBUTE_FIELD, NAME_FIELD};
    let (n, a) = (NAME_FIELD, ATTRIBUTE_FIELD);
    let list = format!(
        "<rdf:li rdf:parseType=\"Resource\"><b:{n}>Die cut</b:{n}><b:{a}>technical</b:{a}>\
         </rdf:li>"
    );
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R {boxes} /Resources {resources} /Contents 4 0 R >>")
            .into_bytes(),
        stream("", content.as_bytes()),
        stream(
            "/Type /Metadata /Subtype /XML",
            &ink_list_packet(&list, true),
        ),
    ];
    assemble(&objects, "")
}

/// The sides of [`staggered_pdf`]'s pages in mm.
pub const STAGGERED_PAGE: [f64; 2] = [84.0, 64.0];
/// [`staggered_pdf`]'s trim box in mm from the page's top left: left, top, right, bottom.
pub const STAGGERED_TRIM: [f64; 4] = [12.0, 12.0, 72.0, 52.0];
/// [`staggered_pdf`]'s die in mm from the page's top left: three columns over the trim box's
/// width, split at x 31.9 and 52.1, each 40 mm tall from y 12, 16.3 and 20.65. At 127 ppi the
/// risers and column 2's steps lie on pixel middles, column 3's steps on a quarter pixel.
pub const STAGGERED_DIE: [[f64; 2]; 12] = [
    [12.0, 12.0],
    [31.9, 12.0],
    [31.9, 16.3],
    [52.1, 16.3],
    [52.1, 20.65],
    [72.0, 20.65],
    [72.0, 60.65],
    [52.1, 60.65],
    [52.1, 56.3],
    [31.9, 56.3],
    [31.9, 52.0],
    [12.0, 52.0],
];
/// The window in [`staggered_pdf`]'s die, column 2: left, top, right, bottom in mm.
pub const STAGGERED_WINDOW: [f64; 4] = [40.0, 26.0, 44.0, 30.0];
/// The square joined to the die's left side on pages 2 and 3: left, top, right, bottom in mm.
pub const STAGGERED_SQUARE: [f64; 4] = [15.0, 30.0, 21.0, 36.0];











pub fn staggered_pdf() -> Vec<u8> {
    let pt = |mm: f64| mm * 72.0 / 25.4;
    let [width, height] = STAGGERED_PAGE;
    let [left, top, right, bottom] = STAGGERED_TRIM;
    // A place in mm from the page's top left, in PDF space.
    let at = |[x, y]: [f64; 2]| format!("{:.6} {:.6}", pt(x), pt(height - y));
    let ring = |points: &[[f64; 2]]| {
        let mut out = String::new();
        for (index, &point) in points.iter().enumerate() {
            out.push_str(&at(point));
            out.push_str(if index == 0 { " m " } else { " l " });
        }
        out.push('h');
        out
    };
    let rect = |[l, t, r, b]: [f64; 4]| ring(&[[l, t], [r, t], [r, b], [l, b]]);
    let piece = |a: [f64; 2], b: [f64; 2]| format!("{} m {} l S\n", at(a), at(b));
    // The die's edges, column 2's bottom edge ([52.1, 56.3] to [31.9, 56.3]) in three.
    let mut edges: Vec<([f64; 2], [f64; 2])> = Vec::new();
    let next = STAGGERED_DIE.iter().cycle().skip(1);
    for (&a, &b) in STAGGERED_DIE.iter().zip(next) {
        if a == [52.1, 56.3] {
            edges.extend([
                (a, [41.0, 56.3]),
                ([41.0, 56.3], [40.0, 56.3]),
                ([40.0, 56.3], b),
            ]);
        } else {
            edges.push((a, b));
        }
    }
    let [sl, st, sr, sb] = STAGGERED_SQUARE;
    let loose = |gap: bool| {
        let count = edges.len();
        let mut out = String::new();
        for pass in 0..2 {
            for step in 0..count {
                let Some(&(a, b)) = edges.get(step * 5 % count) else {
                    continue;
                };
                if gap && (a, b) == ([41.0, 56.3], [40.0, 56.3]) {
                    continue;
                }
                out.push_str(&if pass == 0 { piece(a, b) } else { piece(b, a) });
            }
        }
        out.push_str(&piece([left, top], [left, top]));
        out.push_str(&piece([left, 20.0], [15.0, 20.0]));
        for (a, b) in [
            ([sl, st], [sr, st]),
            ([sr, st], [sr, sb]),
            ([sr, sb], [sl, sb]),
            ([sl, sb], [sl, st]),
            ([left, st], [sl, st]),
            ([left, sb], [sl, sb]),
        ] {
            out.push_str(&piece(a, b));
        }
        out.push_str(&format!("{} S\n", rect(STAGGERED_WINDOW)));
        out
    };
    let die = ring(&STAGGERED_DIE);
    let lines = |inner: String| format!("/OC /L BDC /D CS 1 SCN 0.25 w\n{inner}EMC\n");
    let page_1 = format!(
        "/OP1 gs 1 0 0 0 k {die} f\n0 1 0 0 k {} {die} f*\n{}",
        rect([0.0, 0.0, width, height]),
        lines(format!("{die} S\n{} S\n", rect(STAGGERED_WINDOW))),
    );
    let contents = [page_1, lines(loose(false)), lines(loose(true))];
    let resources = format!(
        "<< /ColorSpace << /D {} >> /ExtGState << /OP1 << /Type /ExtGState /OP true /op true \
         /OPM 1 >> >> /Properties << /L 9 0 R >> >>",
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
    );
    let boxes = format!(
        "/MediaBox [0 0 {:.6} {:.6}] /TrimBox [{:.6} {:.6} {:.6} {:.6}]",
        pt(width),
        pt(height),
        pt(left),
        pt(height - bottom),
        pt(right),
        pt(height - top),
    );
    use crate::ink_list::{ATTRIBUTE_FIELD, NAME_FIELD};
    let (n, a) = (NAME_FIELD, ATTRIBUTE_FIELD);
    let list = format!(
        "<rdf:li rdf:parseType=\"Resource\"><b:{n}>Die cut</b:{n}><b:{a}>technical</b:{a}>\
         </rdf:li>"
    );
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 10 0 R /OCProperties << /OCGs [9 0 R] /D \
          << /OFF [9 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>".to_vec(),
    ];
    for (index, content) in contents.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R {boxes} /Resources {resources} /Contents {} 0 R >>",
                4 + 2 * index
            )
            .into_bytes(),
        );
        objects.push(stream("", content.as_bytes()));
    }
    objects.push(b"<< /Type /OCG /Name (Die line) >>".to_vec());
    objects.push(stream(
        "/Type /Metadata /Subtype /XML",
        &ink_list_packet(&list, true),
    ));
    assemble(&objects, "")
}

/// The sides of [`overlaps_pdf`]'s page in mm.
pub const OVERLAPS_PAGE: [f32; 2] = [60.0, 40.0];

/// The three Yellow grounds of [`overlaps_pdf`] in mm from the page's top left: left, top, right,
/// bottom; as the places after it.
pub const OVERLAPS_GROUNDS: [[f32; 4]; 3] = [
    [3.0, 12.0, 19.0, 28.0],
    [22.0, 12.0, 38.0, 28.0],
    [41.0, 12.0, 57.0, 28.0],
];

/// The hole in the second ground, and the overprinting Cyan square over it, larger by 0.25 mm on
/// every side: the strip between their edges is the overlap.
pub const OVERLAPS_HOLE: [f32; 4] = [27.0, 17.0, 33.0, 23.0];
pub const OVERLAPS_SQUARE: [f32; 4] = [26.75, 16.75, 33.25, 23.25];

/// The spot "S" at 50 % over the third ground.
pub const OVERLAPS_SPOT: [f32; 4] = [45.0, 16.0, 53.0, 24.0];






pub fn overlaps_pdf() -> Vec<u8> {
    let [width, height] = OVERLAPS_PAGE.map(mm);
    let re = |[left, top, right, bottom]: [f32; 4]| {
        let (x, y) = (mm(left), height - mm(bottom));
        format!("{x} {y} {} {} re", mm(right - left), mm(bottom - top))
    };
    let [first, second, third] = OVERLAPS_GROUNDS;
    let [left, top, right, bottom] = first;
    let (x, y) = (mm((left + right) / 2.0), height - mm((top + bottom) / 2.0));
    let (sin, cos) = 30f32.to_radians().sin_cos();
    let (half, side) = (mm(3.0), mm(6.0));
    let content = format!(
        "0 0 1 0 k {} f\n\
         q 1 0 0 0 k {cos} {sin} {} {cos} {x} {y} cm {} {} {side} {side} re f Q\n\
         {} {} f*\n{} f\n\
         /OP1 gs 1 0 0 0 k {} f\n/S cs 0.5 scn {} f\n",
        re(first),
        -sin,
        -half,
        -half,
        re(second),
        re(OVERLAPS_HOLE),
        re(third),
        re(OVERLAPS_SQUARE),
        re(OVERLAPS_SPOT),
    );
    let resources = format!(
        "<< /ColorSpace << /S {} >> /ExtGState << /OP1 << /Type /ExtGState /OP true /op true \
         /OPM 1 >> >> >>",
        separation("S", [0.0, 0.5, 1.0, 0.0]),
    );
    pages_pdf(width, height, &[(resources, content.into_bytes())])
}

/// [`overprints_pdf`]'s places of 4, 3, 2 and 1 inks, side by side from the left, and its two places
/// of 2 side by side, in mm from the top left: left, top, right, bottom.
pub const OVERPRINTS_PLACES: [[f32; 4]; 4] = [
    [5.1, 5.1, 17.6, 19.1],
    [17.6, 5.1, 30.1, 19.1],
    [30.1, 5.1, 42.6, 19.1],
    [42.6, 5.1, 55.1, 19.1],
];
pub const OVERPRINTS_PAIR: [[f32; 4]; 2] = [[5.1, 22.1, 30.1, 35.1], [30.1, 22.1, 55.1, 35.1]];





pub fn overprints_pdf() -> Vec<u8> {
    let [width, height] = OVERLAPS_PAGE.map(mm);
    let re = |[left, top, right, bottom]: [f32; 4]| {
        let (x, y) = (mm(left), height - mm(bottom));
        format!("{x} {y} {} {} re", mm(right - left), mm(bottom - top))
    };
    let [four, three, two, one] = OVERPRINTS_PLACES;
    let [first, second] = OVERPRINTS_PAIR;
    let to = |last: [f32; 4]| re([four[0], four[1], last[2], last[3]]);
    let both = re([first[0], first[1], second[2], second[3]]);
    let content = format!(
        "/OP1 gs 0 0 1 0 k {} {both} f\n0 1 0 0 k {} f\n1 0 0 0 k {} f\n0 0 0 1 k {} f\n\
         0 1 0 0 k {} f\n1 0 0 0 k {} f\n",
        to(one),
        to(two),
        to(three),
        to(four),
        re(first),
        re(second),
    );
    let resources = "<< /ExtGState << /OP1 << /Type /ExtGState /OP true /op true /OPM 1 >> >> >>";
    pages_pdf(
        width,
        height,
        &[(resources.to_string(), content.into_bytes())],
    )
}

/// The tints of [`flexo_pdf`]'s two rows of Magenta in tenths of a percent:
/// in the file, and what they print as at 2 / 5 / 50.
pub const FLEXO_ROWS: [[u32; 9]; 2] = [
    [0, 10, 20, 30, 50, 100, 250, 500, 750],
    [0, 0, 50, 59, 78, 125, 266, 500, 750],
];

/// The fills of the third row of [`flexo_pdf`], painted on each square one over the other: a tone
/// with a Cyan of 1 % and the same without it, the spot "S" and "Die cut" at 1 %, a light Magenta
/// under the spot "W" at 60 %.
pub const FLEXO_TONES: [&[&str]; 5] = [
    &["0.01 0.08 0.1 0 k"],
    &["0 0.08 0.1 0 k"],
    &["/S cs 0.01 scn"],
    &["/D cs 0.01 scn"],
    &["0 0.04 0 0 k", "/W cs 0.6 scn"],
];

/// The place of square `index` of row `row` of [`flexo_pdf`] in mm from the page's top left:
/// left, top, right, bottom.
pub fn flexo_square(row: usize, index: usize) -> [f32; 4] {
    let [left, _, right, _] = breaks_square(index);
    let top = 5.0 + 10.0 * row as f32;
    [left, top, right, top + 8.0]
}

/// The fade of [`flexo_pdf`] in mm: Cyan 20 % at the left edge, 0 at the right one.
pub const FLEXO_FADE: [f32; 4] = [10.0, 45.0, 90.0, 85.0];





pub fn flexo_pdf() -> Vec<u8> {
    let side = mm(BREAKS_SIDE);
    let mut content = "/OP1 gs ".to_string();
    let mut fill = |row: usize, index: usize, paint: &str| {
        let [left, top, right, bottom] = flexo_square(row, index);
        let (x, y) = (mm(left), side - mm(bottom));
        let (w, h) = (mm(right - left), mm(bottom - top));
        content.push_str(&format!("{paint} {x} {y} {w} {h} re f\n"));
    };
    for (row, tints) in FLEXO_ROWS.iter().enumerate() {
        for (index, tenths) in tints.iter().enumerate().filter(|(_, tenths)| **tenths > 0) {
            fill(row, index, &format!("0 0.{tenths:03} 0 0 k"));
        }
    }
    for (index, paints) in FLEXO_TONES.iter().enumerate() {
        for paint in *paints {
            fill(FLEXO_ROWS.len(), index, paint);
        }
    }
    let [left, top, right, bottom] = FLEXO_FADE;
    let (x, y) = (mm(left), side - mm(bottom));
    let (w, h) = (mm(right - left), mm(bottom - top));
    content.push_str(&format!("q {x} {y} {w} {h} re W n /F sh Q\n"));
    let resources = format!(
        "<< /ColorSpace << /S {} /D {} /W {} >> /ExtGState << /OP1 << /Type /ExtGState \
         /OP true /op true /OPM 1 >> >> /Shading << /F << /ShadingType 2 /ColorSpace \
         /DeviceCMYK /Coords [{x} 0 {} 0] /Function << /FunctionType 2 /Domain [0 1] \
         /C0 [0.2 0 0 0] /C1 [0 0 0 0] /N 1 >> >> >> >>",
        separation("S", [0.0, 0.5, 1.0, 0.0]),
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
        separation("W", [0.0, 0.0, 0.0, 0.1]),
        mm(right),
    );
    pages_pdf(side, side, &[(resources, content.into_bytes())])
}




pub fn names_pdf() -> Vec<u8> {
    let resources_1 = format!(
        "<< /ColorSpace << /G {} /A {} >> >>",
        separation("Gr#C3#BCn", [0.0, 0.0, 1.0, 0.0]),
        separation("All", [1.0, 1.0, 1.0, 1.0]),
    );
    let page_1 = b"1 1 1 1 k 10 10 20 20 re f /G cs 1 scn 40 10 20 20 re f \
/A cs 1 scn 70 10 20 20 re f"
        .to_vec();
    let spot = || {
        (
            format!(
                "<< /ColorSpace << /S {} >> >>",
                separation("S2", [0.0, 1.0, 0.0, 0.0])
            ),
            b"/S cs 1 scn 10 10 20 20 re f".to_vec(),
        )
    };
    pages_pdf(100.0, 100.0, &[(resources_1, page_1), spot(), spot()])
}

/// One page of 100 × 100 points with the spot "X" of two Separation spaces: one over DeviceCMYK, a
/// magenta, and one over DeviceGray.
pub fn two_separations_pdf() -> Vec<u8> {
    let resources = format!(
        "<< /ColorSpace << /A {} /B [/Separation /X /DeviceGray << /FunctionType 2 /Domain [0 1] \
         /C0 [1] /C1 [0.5] /N 1 >>] >> >>",
        separation("X", [0.0, 1.0, 0.0, 0.0])
    );
    let content = b"/A cs 1 scn 10 10 20 20 re f /B cs 1 scn 50 10 20 20 re f".to_vec();
    pages_pdf(100.0, 100.0, &[(resources, content)])
}

/// One page of 100 × 100 points with a DeviceN of "X" and "Y" set before a Separation "X", whose
/// color is the one the DeviceN gives X alone.
pub fn mix_first_pdf() -> Vec<u8> {
    let resources = format!(
        "<< /ColorSpace << /N [/DeviceN [/X /Y] /DeviceCMYK 5 0 R] /X {} >> >>",
        separation("X", [0.0, 1.0, 0.0, 0.0])
    );
    let function = stream(
        "/FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1]",
        b"{ 0 3 1 roll 0 }",
    );
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources {resources} \
             /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream(
            "",
            b"/N cs 1 1 scn 10 10 20 20 re f /X cs 1 scn 50 10 20 20 re f",
        ),
        function,
    ];
    assemble(&objects, "")
}

/// The layers of [`layers_pdf`] in `/OCGs` order, objects 5 to 13, each `(name, its page 1
/// properties tag, its page 1 content)`. Text and Images are
/// drawn inside Artwork's marked content; Dieline's content is the form `/Die`, whose `/OC` is
/// Dieline.
pub const LAYER_SHAPES: [(&str, &str, &str); 9] = [
    ("Artwork", "Art", "0 0 0 1 K 4 w 10 10 180 180 re S"),
    ("Text", "Txt", "0 0 0 1 k 30 150 100 10 re f"),
    ("Images", "Img", "1 0 0 0 k 30 100 40 40 re f"),
    ("English", "En", "0 1 0 0 k 30 80 100 10 re f"),
    ("Deutsch", "De", "0 0 1 0 k 30 60 100 10 re f"),
    ("Dieline", "Die", "/Die Do"),
    ("Varnish", "Var", "/Var cs 1 scn 120 100 40 40 re f"),
    ("Notes", "Not", "0 0 0 0.5 k 110 30 25 25 re f"),
    ("Old version", "Old", "0 1 1 0 k 145 30 25 25 re f"),
];

/// The OCG dictionaries of [`LAYER_SHAPES`]: Dieline off in print by its usage, Notes of the
/// intent Design; processing steps (ISO 19593-1) on Dieline, with a type, and on Varnish, a group
/// alone.
fn ocg(name: &str) -> Vec<u8> {
    let extra = match name {
        "Dieline" => {
            " /Usage << /Print << /PrintState /OFF >> >> /GTS_Metadata << /GTS_ProcStepsGroup \
             /Structural /GTS_ProcStepsType /Cutting >>"
        }
        "Varnish" => " /GTS_Metadata << /GTS_ProcStepsGroup /Varnish >>",
        "Notes" => " /Intent /Design",
        _ => "",
    };
    format!("<< /Type /OCG /Name ({name}){extra} >>").into_bytes()
}

/// Page 1's content of [`layers_pdf`]: every layer in its marked content (`None`), or only the
/// shapes of the `shown` layers, in the same order, without marked content.
fn layers_content(shown: Option<&[&str]>) -> Vec<u8> {
    let mut out = String::new();
    for (name, tag, ops) in LAYER_SHAPES {
        let line = match (shown, name) {
            (Some(shown), _) if shown.contains(&name) => format!("{ops}\n"),
            (Some(_), _) => continue,
            (None, "Dieline") => format!("{ops}\n"),
            // Artwork's marked content stays open over Text and Images.
            (None, "Artwork") => format!("/OC /{tag} BDC {ops}\n"),
            (None, "Images") => format!("/OC /{tag} BDC {ops} EMC\nEMC\n"),
            (None, _) => format!("/OC /{tag} BDC {ops} EMC\n"),
        };
        out.push_str(&line);
    }
    out.into_bytes()
}

/// The die line form: a stroked square in the Separation "Die cut", `/OC` Dieline when `oc`.
fn die_form(oc: bool) -> Vec<u8> {
    let dict = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 200]{} /Resources << /ColorSpace << \
         /Die {} >> >>",
        if oc { " /OC 10 0 R" } else { "" },
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0])
    );
    stream(&dict, b"/Die CS 1 SCN 1 w 20 20 160 160 re S")
}

/// The name of `/D` in the layers sample.
const LAYERS_NAME: &str = "Layers sample";

/// `name` is `/D`'s; `configs` is the text of `/Configs`, its key and its array, or empty.
fn layers_file(order: bool, shown: Option<&[&str]>, name: &str, configs: &str) -> Vec<u8> {
    let properties: Vec<String> = LAYER_SHAPES
        .iter()
        .enumerate()
        .filter(|(_, (name, _, _))| *name != "Dieline")
        .map(|(index, (_, tag, _))| format!("/{tag} {} 0 R", 5 + index))
        .collect();
    let resources = format!(
        "<< /Properties << {} >> /XObject << /Die 15 0 R >> /ColorSpace << /Var {} >> >>",
        properties.join(" "),
        separation("Varnish", [0.1, 0.0, 0.3, 0.0])
    );
    let order = if order {
        "/Order [5 0 R [6 0 R 7 0 R] [(Languages) 8 0 R 9 0 R] 10 0 R 11 0 R 12 0 R] "
    } else {
        ""
    };
    let catalog = match shown {
        Some(_) => String::from("<< /Type /Catalog /Pages 2 0 R >>"),
        None => format!(
            "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R 7 0 R 8 0 R \
             9 0 R 10 0 R 11 0 R 12 0 R 13 0 R] /D << /Name ({name}) {order}\
             /OFF [9 0 R 12 0 R 13 0 R] /RBGroups [[8 0 R 9 0 R]] /Locked [11 0 R] \
             /AS [<< /Event /Print /Category [/Print] /OCGs [10 0 R] >>] >>{configs} >> >>"
        ),
    };
    let kids = if shown.is_some() {
        "[3 0 R] /Count 1"
    } else {
        "[3 0 R 4 0 R] /Count 2"
    };
    let mut objects: Vec<Vec<u8>> = vec![
        catalog.into_bytes(),
        format!("<< /Type /Pages /Kids {kids} >>").into_bytes(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources {resources} \
             /Contents 14 0 R >>"
        )
        .into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Properties \
          << /Art 5 0 R >> /XObject << /Die 15 0 R >> >> /Contents 16 0 R >>"
            .to_vec(),
    ];
    objects.extend(LAYER_SHAPES.iter().map(|(name, _, _)| ocg(name)));
    objects.push(stream("", &layers_content(shown)));
    objects.push(die_form(shown.is_none()));
    objects.push(stream(
        "",
        b"/OC /Art BDC 0 0 0 1 K 4 w 10 10 180 180 re S EMC /Die Do",
    ));
    assemble(&objects, "")
}

/// The layers sample: two pages of 200 × 200 points, an OCG
/// per layer of [`LAYER_SHAPES`]. `/Order [Artwork [Text Images] [(Languages) English Deutsch]
/// Dieline Varnish Notes]`, `/OFF [Deutsch Notes Old version]`, `/RBGroups [[English Deutsch]]`,
/// `/Locked [Varnish]`, Dieline on in `/D` and off in print by the Print event's `/AS`; Old
/// version in no `/Order` place. Page 2: Artwork's frame and the die line form.
pub fn layers_pdf() -> Vec<u8> {
    layers_file(true, None, LAYERS_NAME, "")
}

/// [`layers_pdf`] with three entries of `/Configs`: "Deutsch",
/// `/OFF` English and Old version and the Print event's `/AS` over Dieline, no `/Order`,
/// `/RBGroups` or `/Locked`; a null; and one without a name, all off but Artwork, Text and Deutsch,
/// `/Order [Notes [Artwork]]`, `/RBGroups []`, `/Locked [Artwork]`.
pub fn configurations_pdf() -> Vec<u8> {
    configurations_named(LAYERS_NAME, "Deutsch")
}

/// [`configurations_pdf`] with other names of `/D` and of the first entry, in ASCII without
/// parentheses or backslashes.
pub fn configurations_named(default: &str, first: &str) -> Vec<u8> {
    let configs = format!(
        " /Configs [<< /Name ({first}) /OFF [8 0 R 13 0 R] \
         /AS [<< /Event /Print /Category [/Print] /OCGs [10 0 R] >>] >> null \
         << /BaseState /OFF /ON [5 0 R 6 0 R 9 0 R] /Order [12 0 R [5 0 R]] \
         /RBGroups [] /Locked [5 0 R] >>]"
    );
    layers_file(true, None, default, &configs)
}

/// [`layers_pdf`] without `/Order`.
pub fn layers_pdf_unordered() -> Vec<u8> {
    layers_file(false, None, LAYERS_NAME, "")
}

/// [`layers_pdf`]'s page 1 alone with the shapes of the `shown` layers only and no optional
/// content: the oracle of a drawing with those layers shown.
pub fn layers_rewrite(shown: &[&str]) -> Vec<u8> {
    layers_file(true, Some(shown), LAYERS_NAME, "")
}

/// The name of object 10 of [`stray_layers_pdf`], in its file in UTF-16BE (ISO 32000-2, 7.9.2.2).
pub const STRAY_NAME: &str = "Βερνίκι 1";

/// Two pages of 200 × 200 points cropped to `[10 10 190 190]`, on which the engine has notes of
/// layers and of a form. The layers, the "Dieline" 5, the
/// "Empty" 6 and [`STRAY_NAME`] 10 missing from the catalog's `/OCGs`, the "Off" 7 with an intent of
/// no meaning and the "Listed off" 9 off; the membership dictionary 8 over 5; 12 of no type; and the
/// form 11 with an operand too many on a `re` that paints nothing, a warning on its stream that concerns
/// no object the engine records. Page 1, black fills: under 5 the rectangles
/// `[20 20 50 50]`, `[170 150 230 170]` past the crop box, `[400 400 420 420]` off the page, and a line
/// of width 0 from (20, 180) to (100, 180); under 6 nothing; under 7 `[60 60 80 80]`; under 8
/// `[100 20 120 40]`; under 9 and in it 10 `[140 20 160 40]`; under 12 `[20 100 30 110]` and the form
/// 13, whose `/BBox` is the page's, with `[30 30 35 35]`; the form 11, 40 × 30, at (60, 120), (120,
/// 120) and off the page, and under 9 at (20, 160). Page 2: under 5 `[40 40 60 60]`, under 9 the form
/// 11 at (20, 160).
pub fn stray_layers_pdf() -> Vec<u8> {
    let page = |content: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /CropBox [10 10 190 190] \
             /Resources << /Properties << /L5 5 0 R /L6 6 0 R /L7 7 0 R /L8 8 0 R /L9 9 0 R \
             /L10 10 0 R /L12 12 0 R >> /XObject << /F 11 0 R /G 13 0 R >> >> \
             /Contents {content} 0 R >>"
        )
        .into_bytes()
    };
    let page_1 = b"0 0 0 1 k 0 0 0 1 K \
/OC /L5 BDC 20 20 30 30 re f 170 150 60 20 re f 400 400 20 20 re f \
0 w 20 180 m 100 180 l S EMC \
/OC /L6 BDC EMC \
/OC /L7 BDC 60 60 20 20 re f EMC \
/OC /L8 BDC 100 20 20 20 re f EMC \
/OC /L9 BDC /OC /L10 BDC 140 20 20 20 re f EMC EMC \
/OC /L12 BDC 20 100 10 10 re f /G Do EMC \
q 1 0 0 1 60 120 cm /F Do Q q 1 0 0 1 120 120 cm /F Do Q q 1 0 0 1 300 300 cm /F Do Q \
/OC /L9 BDC q 1 0 0 1 20 160 cm /F Do Q EMC";
    let page_2 = b"0 0 0 1 k /OC /L5 BDC 40 40 20 20 re f EMC \
/OC /L9 BDC q 1 0 0 1 20 160 cm /F Do Q EMC";
    let mut named = b"<< /Type /OCG /Name <FEFF".to_vec();
    for unit in STRAY_NAME.encode_utf16() {
        named.extend_from_slice(format!("{unit:04X}").as_bytes());
    }
    named.extend_from_slice(b"> >>");
    let spot = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 30] /Resources << /ColorSpace << /S {} >> >>",
        separation("Spot", [0.0, 1.0, 0.0, 0.0])
    );
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R 9 0 R] /D << /OFF \
          [7 0 R 9 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 14 0 R] /Count 2 >>".to_vec(),
        page(4),
        stream("", page_1),
        b"<< /Type /OCG /Name (Dieline) >>".to_vec(),
        b"<< /Type /OCG /Name (Empty) >>".to_vec(),
        b"<< /Type /OCG /Name (Off) /Intent /Bogus >>".to_vec(),
        b"<< /Type /OCMD /OCGs 5 0 R /P /Bogus >>".to_vec(),
        b"<< /Type /OCG /Name (Listed off) >>".to_vec(),
        named,
        stream(&spot, b"/S cs 1 scn 9 0 0 40 30 re n 0 0 40 30 re f"),
        b"<< /Name (No type) >>".to_vec(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 200] /Resources << >>",
            b"0 0 0 1 k 30 30 5 5 re f",
        ),
        page(15),
        stream("", page_2),
    ];
    assemble(&objects, "")
}

/// The membership dictionary of [`membership_forms_pdf`] that is an object of its own.
pub const MEMBERSHIP: [u32; 2] = [5, 0];

/// Two pages, each with the same two forms, one after the other, under membership dictionaries (ISO
/// 32000-2, 8.11.2.2) of the layers "A" and "B", both on: the first under [`MEMBERSHIP`], shown
/// while both are on, the second under a direct one over "A" alone.
pub fn membership_forms_pdf() -> Vec<u8> {
    let objects = vec![
        b"<< /Type /OCG /Name (A) >>".to_vec(),
        b"<< /Type /OCG /Name (B) >>".to_vec(),
        b"<< /Type /OCMD /OCGs [3 0 R 4 0 R] /P /AllOn >>".to_vec(),
        form("/OC 5 0 R", "<< >>", "0 0 0 1 k 10 10 30 30 re f"),
        form(
            "/OC << /Type /OCMD /OCGs 3 0 R >>",
            "<< >>",
            "0 0 0 1 k 60 10 30 30 re f",
        ),
    ];
    let page = ["", "<< /XObject << /F 6 0 R /G 7 0 R >> >>", "/F Do /G Do"].map(String::from);
    objects_pages_pdf(
        "/OCProperties << /OCGs [3 0 R 4 0 R] /D << >> >>",
        objects,
        &[page.clone(), page],
    )
}

/// A page of 100 × 100 points with one black square, 10 to 90, under a membership dictionary whose
/// two readings differ: its `/OCGs` with the `/P` AnyOn is one layer, off, so by them the square is
/// hidden; its `/VE` is Not of that layer, so by the expression, which has preference, it shows
/// (ISO 32000-2, 8.11.2.2).
pub fn expression_pdf() -> Vec<u8> {
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R] /D << /OFF [5 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Properties \
          << /M 6 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream("", b"/OC /M BDC 0 0 0 1 k 10 10 80 80 re f EMC"),
        b"<< /Type /OCG /Name (Off) >>".to_vec(),
        b"<< /Type /OCMD /OCGs [5 0 R] /P /AnyOn /VE [/Not 5 0 R] >>".to_vec(),
    ];
    assemble(&objects, "")
}

/// A zlib stream (RFC 1950) of `count` copies of the 4 bytes `pixel` in one fixed-Huffman block
/// (RFC 1951, 3.2.6): the first pixel as literals, then matches of 258 at distance 4, the rest
/// as literals.
fn zlib_repeated(pixel: [u8; 4], count: usize) -> Vec<u8> {
    struct Bits {
        out: Vec<u8>,
        bit: u32,
        held: u32,
    }
    impl Bits {
        fn put(&mut self, value: u32, bits: u32) {
            for index in 0..bits {
                self.held |= ((value >> index) & 1) << self.bit;
                self.bit += 1;
                if self.bit == 8 {
                    self.out.push(self.held as u8);
                    self.bit = 0;
                    self.held = 0;
                }
            }
        }
        /// A Huffman code, its most significant bit first.
        fn code(&mut self, code: u32, bits: u32) {
            for index in (0..bits).rev() {
                self.put((code >> index) & 1, 1);
            }
        }
        fn literal(&mut self, byte: u8) {
            let byte = u32::from(byte);
            if byte < 144 {
                self.code(0x30 + byte, 8);
            } else {
                self.code(0x190 + byte - 144, 9);
            }
        }
    }
    let total = 4 * count;
    let mut bits = Bits {
        out: vec![0x78, 0x01],
        bit: 0,
        held: 0,
    };
    bits.put(1, 1); // BFINAL
    bits.put(1, 2); // BTYPE 01, fixed codes
    for byte in pixel {
        bits.literal(byte);
    }
    let mut done = 4;
    while total - done >= 258 {
        bits.code(0xC5, 8); // length code 285: 258
        bits.code(3, 5); // distance code 3: 4
        done += 258;
    }
    for byte in pixel.iter().cycle().skip(done % 4).take(total - done) {
        bits.literal(*byte);
    }
    bits.code(0, 7); // end of block
    if bits.bit > 0 {
        bits.out.push(bits.held as u8);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in pixel.iter().cycle().take(total) {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    bits.out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    bits.out
}




pub fn layers_heavy_pdf() -> Vec<u8> {
    let mut content = String::from("/OC /Art BDC\n");
    let fills = [
        "1 0 0 0 k",
        "0 1 0 0 k",
        "0 0 1 0 k",
        "0 0 0 1 k",
        "/DC cs 1 scn",
    ];
    for (index, fill) in fills.iter().cycle().take(20_000).enumerate() {
        let (x, y) = (20 + (index % 200) * 2, 40 + (index / 200) * 3);
        content.push_str(&format!("{} {x} {y} 2 2 re f\n", fill));
    }
    content.push_str("q 400 0 0 400 100 400 cm /Im Do Q\nEMC\n/Die Do\n");
    let image = zlib_repeated([51, 25, 0, 0], 3000 * 3000);
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [4 0 R 5 0 R] /D << \
          /Order [4 0 R 5 0 R] /AS [<< /Event /Print /Category [/Print] /OCGs [5 0 R] >>] \
          >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Properties \
             << /Art 4 0 R >> /XObject << /Im 7 0 R /Die 8 0 R >> /ColorSpace << /DC {} >> \
             >> /Contents 6 0 R >>",
            separation("Die#20cut", [0.0, 1.0, 0.0, 0.0])
        )
        .into_bytes(),
        ocg("Artwork"),
        b"<< /Type /OCG /Name (Dieline) /Usage << /Print << /PrintState /OFF >> >> >>".to_vec(),
        stream("", content.as_bytes()),
        stream(
            "/Type /XObject /Subtype /Image /Width 3000 /Height 3000 /ColorSpace /DeviceCMYK \
             /BitsPerComponent 8 /Filter /FlateDecode",
            &image,
        ),
        stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 595 842] /OC 5 0 R /Resources << \
                 /ColorSpace << /Die {} >> >>",
                separation("Die#20cut", [0.0, 1.0, 0.0, 0.0])
            ),
            b"/Die CS 1 SCN 1 w 20 20 555 802 re S",
        ),
    ];
    assemble(&objects, "")
}

/// One page of 200 × 100 points, its resources and content, under a catalog with `catalog`'s
/// extra entries; `extra` objects numbered from 5.
fn catalog_pdf(catalog: &str, resources: &str, content: &str, extra: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources {resources} \
             /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream("", content.as_bytes()),
    ];
    objects.extend(extra);
    assemble(&objects, "")
}

/// A two-input type 4 function to DeviceCMYK, for a DeviceN [a b] (ISO 32000-1, 7.10.5).
fn two_to_cmyk() -> Vec<u8> {
    stream(
        "/FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1]",
        b"{ pop pop 0.5 0.5 0 0 }",
    )
}

/// an output intent whose mixing hints give `Solidities` White 1, Gold 0.7,
/// Bronze 0.5, Silver 0.3, Black 1, Copper 1 and `PrintingOrder` [Cyan Magenta Yellow Black
/// Silver Gold Bronze Copper White]; a DeviceN [Copper Tin] whose attributes give `Solidities`
/// Copper 0, `Default` 1 and `PrintingOrder` [Copper Tin]. Fills: White, Gold, Bronze, Silver as
/// Separations, the DeviceN, Lead, DeviceCMYK, a Separation Black.
pub fn hints_pdf() -> Vec<u8> {
    let intent = "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier \
                  (Custom) /MixingHints << /Solidities << /White 1 /Gold 0.7 /Bronze 0.5 \
                  /Silver 0.3 /Black 1 /Copper 1 >> /PrintingOrder [/Cyan /Magenta /Yellow \
                  /Black /Silver /Gold /Bronze /Copper /White] >> >>]";
    let resources = format!(
        "<< /ColorSpace << /W {} /G {} /B {} /S {} /D [/DeviceN [/Copper /Tin] /DeviceCMYK \
         5 0 R << /MixingHints << /Solidities << /Copper 0 /Default 1 >> /PrintingOrder \
         [/Copper /Tin] >> >>] /L {} /K {} >> >>",
        separation("White", [0.0, 0.0, 0.0, 0.0]),
        separation("Gold", [0.0, 0.2, 0.8, 0.1]),
        separation("Bronze", [0.0, 0.4, 0.8, 0.3]),
        separation("Silver", [0.0, 0.0, 0.0, 0.3]),
        separation("Lead", [0.0, 0.0, 0.0, 0.6]),
        separation("Black", [0.0, 0.0, 0.0, 1.0]),
    );
    let content = "/W cs 1 scn 0 0 20 20 re f /G cs 1 scn 20 0 20 20 re f \
                   /B cs 1 scn 40 0 20 20 re f /S cs 1 scn 60 0 20 20 re f \
                   /D cs 1 1 scn 80 0 20 20 re f /L cs 1 scn 100 0 20 20 re f \
                   0 0 0 1 k 120 0 20 20 re f /K cs 1 scn 140 0 20 20 re f";
    catalog_pdf(intent, &resources, content, vec![two_to_cmyk()])
}

/// two output intents and no mixing hints. The first intent's private per-ink
/// dictionary, with `dictionary`: Cyan by offset; Gold by the seen spelling of letterpress;
/// "Stamp ink" by an invented method, "HotStamp"; White `Unknown`; Silver a number for its
/// method; no entry for Lead; "Ghost", an ink the document does not list. The second intent's
/// dictionary names Lead. Fills: DeviceCMYK and Separations Gold, Stamp ink, White, Silver,
/// Lead.
pub fn methods_pdf(dictionary: bool) -> Vec<u8> {
    use crate::ink_methods::{DICTIONARY, METHOD_KEY};
    let entry = |ink: &str, method: &str| format!("/{ink} << /{METHOD_KEY} {method} >>");
    let intent = |entries: &[String]| {
        let inks = if dictionary {
            format!(" /{DICTIONARY} << {} >>", entries.join(" "))
        } else {
            String::new()
        };
        format!("<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Custom){inks} >>")
    };
    let first = intent(&[
        entry("Cyan", "/OffsetLithography"),
        entry("Gold", "/LetterPress"),
        entry("Stamp#20ink", "/HotStamp"),
        entry("White", "/Unknown"),
        entry("Silver", "5"),
        entry("Ghost", "/Rotogravure"),
    ]);
    let second = intent(&[entry("Lead", "/Flexography")]);
    let resources = format!(
        "<< /ColorSpace << /G {} /P {} /W {} /S {} /L {} >> >>",
        separation("Gold", [0.0, 0.2, 0.8, 0.1]),
        separation("Stamp#20ink", [0.0, 1.0, 0.0, 0.0]),
        separation("White", [0.0, 0.0, 0.0, 0.0]),
        separation("Silver", [0.0, 0.0, 0.0, 0.3]),
        separation("Lead", [0.0, 0.0, 0.0, 0.6]),
    );
    let content = "0 0 0 1 k 0 0 20 20 re f /G cs 1 scn 20 0 20 20 re f \
                   /P cs 1 scn 40 0 20 20 re f /W cs 1 scn 60 0 20 20 re f \
                   /S cs 1 scn 80 0 20 20 re f /L cs 1 scn 100 0 20 20 re f";
    catalog_pdf(
        &format!("/OutputIntents [{first} {second}]"),
        &resources,
        content,
        Vec::new(),
    )
}

/// The XMP packet of [`ink_list_pdf`]: the document's ink list under the prefixes `a:` and `b:`
/// for the reader's URIs, fields as child elements and as attributes; `closed` false leaves the
/// list's element unclosed.
fn ink_list_xmp(closed: bool) -> Vec<u8> {
    use crate::ink_list::{ATTRIBUTE_FIELD, NAME_FIELD};
    let (n, a) = (NAME_FIELD, ATTRIBUTE_FIELD);
    let element = |name: &str, attribute: &str| {
        format!(
            "<rdf:li rdf:parseType=\"Resource\"><b:{n}>{name}</b:{n}><b:{a}>{attribute}</b:{a}>\
             </rdf:li>"
        )
    };
    let attributes =
        |name: &str, attribute: &str| format!("<rdf:li b:{n}=\"{name}\" b:{a}=\"{attribute}\"/>");
    let entries = [
        element("Die cut", "technical"),
        attributes("Green", "varnish"),
        format!("<rdf:li><rdf:Description b:{n}=\"White\" b:{a}=\"opaque\"/></rdf:li>"),
        element("cyan", "normal"),
        attributes("Gold", "glossy"),
        element("Nowhere", "opaque"),
    ];
    ink_list_packet(&entries.concat(), closed)
}

/// An XMP packet of the document's ink list whose `rdf:Seq` holds `entries`; `closed` false leaves
/// the list's element unclosed.
fn ink_list_packet(entries: &str, closed: bool) -> Vec<u8> {
    use crate::ink_list::{FIELD_NS, LIST_NAME, LIST_NS};
    let close = if closed {
        format!("</a:{LIST_NAME}>")
    } else {
        String::new()
    };
    format!(
        "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta \
         xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
         xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
         rdf:about=\"\" xmlns:a=\"{LIST_NS}\" xmlns:b=\"{FIELD_NS}\"><a:{LIST_NAME}><rdf:Seq>{}\
         </rdf:Seq>{close}</rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>",
        entries
    )
    .into_bytes()
}

fn ink_list_file(closed: bool) -> Vec<u8> {
    let catalog = "/Metadata 5 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX \
                   /OutputConditionIdentifier (Custom) /MixingHints << /Solidities << /White 0 \
                   /Green 0 >> >> >>]";
    let resources = format!(
        "<< /ColorSpace << /D {} /G {} /W {} /O {} >> >>",
        separation("Die#20cut", [0.0, 1.0, 0.0, 0.0]),
        separation("Green", [0.8, 0.0, 1.0, 0.0]),
        separation("White", [0.0, 0.0, 0.0, 0.0]),
        separation("Gold", [0.0, 0.2, 0.8, 0.1]),
    );
    let content = "/D cs 1 scn 0 0 20 20 re f /G cs 1 scn 20 0 20 20 re f \
                   /W cs 1 scn 40 0 20 20 re f /O cs 1 scn 60 0 20 20 re f \
                   1 0 0 0 k 80 0 20 20 re f";
    let xmp = stream("/Type /Metadata /Subtype /XML", &ink_list_xmp(closed));
    catalog_pdf(catalog, &resources, content, vec![xmp])
}

/// the ink list Die cut `technical`, Green `varnish`, White `opaque`, `cyan`
/// (lowercase) `normal`, Gold `glossy`, "Nowhere" `opaque` (not painted); an output intent whose
/// `Solidities` name only White 0 and Green 0; Separations Die cut, Green, White, Gold and a
/// DeviceCMYK fill.
pub fn ink_list_pdf() -> Vec<u8> {
    ink_list_file(true)
}

/// [`ink_list_pdf`] with the ink list's element left unclosed: a packet the XMP reader refuses.
pub fn ink_list_broken_pdf() -> Vec<u8> {
    ink_list_file(false)
}

/// page 1 paints DeviceCMYK with no `/HT`, under `/HT /Default`, under H120 (a
/// type 5: Cyan 120 lpi 15°, `Default` 120 lpi 45°, each `SimpleDot` with the private dot name
/// "XR1") and under H120b (Cyan at 22.5°); Green and Gold under H150 (a type 5: `Default` 150
/// lpi 45°, dot name "C"; Gold a type 6); Silver under 133.33 lpi 7.5° `/Round` with no
/// extension; Tin under 120 lpi 45° and 120.04 lpi 45°, each with an extension and no dot name;
/// Lead under 100 lpi 0° with a function; Copper under a type 1 with no `/Angle`; Zinc under a
/// type 6. Page 2: one DeviceCMYK fill with no `/HT`.
pub fn screens_pdf() -> Vec<u8> {
    use crate::screens::{DOT_NAME, EXTENSION};
    let type1 = |frequency: &str, angle: &str, spot: &str, extension: &str| {
        format!(
            "<< /Type /Halftone /HalftoneType 1 /Frequency {frequency} {angle} /SpotFunction \
             {spot} {extension} >>"
        )
    };
    let dot = |name: &str| format!("/{EXTENSION} << /{DOT_NAME} /{name} >>");
    let empty = format!("/{EXTENSION} << >>");
    let h120 = |cyan: &str| {
        format!(
            "<< /Type /Halftone /HalftoneType 5 /Cyan {} /Default {} >>",
            type1("120", &format!("/Angle {cyan}"), "/SimpleDot", &dot("XR1")),
            type1("120", "/Angle 45", "/SimpleDot", &dot("XR1")),
        )
    };
    let threshold = || {
        stream(
            "/Type /Halftone /HalftoneType 6 /Width 2 /Height 2",
            &[0, 64, 128, 192],
        )
    };
    let gs = [
        ("GD", String::from("/Default")),
        ("G1", h120("15")),
        ("G2", h120("22.5")),
        (
            "G3",
            format!(
                "<< /Type /Halftone /HalftoneType 5 /Default {} /Gold 8 0 R >>",
                type1("150", "/Angle 45", "/SimpleDot", &dot("C"))
            ),
        ),
        ("G4", type1("133.33", "/Angle 7.5", "/Round", "")),
        ("G5", type1("120", "/Angle 45", "/SimpleDot", &empty)),
        ("G6", type1("120.04", "/Angle 45", "/SimpleDot", &empty)),
        ("G7", type1("100", "/Angle 0", "7 0 R", "")),
        ("G8", type1("120", "", "/Round", "")),
        ("G9", String::from("9 0 R")),
    ];
    let states: Vec<String> = gs
        .iter()
        .map(|(name, ht)| format!("/{name} << /HT {ht} >>"))
        .collect();
    let spaces = [
        ("Gr", "Green"),
        ("Go", "Gold"),
        ("Si", "Silver"),
        ("Ti", "Tin"),
        ("Le", "Lead"),
        ("Co", "Copper"),
        ("Zi", "Zinc"),
    ];
    let spaces: Vec<String> = spaces
        .iter()
        .map(|(key, name)| format!("/{key} {}", separation(name, [0.0, 0.0, 0.0, 0.5])))
        .collect();
    let resources = format!(
        "<< /ExtGState << {} >> /ColorSpace << {} >> >>",
        states.join(" "),
        spaces.join(" ")
    );
    let content = "0.5 0 0 0 k 0 0 10 10 re f /GD gs 10 0 10 10 re f /G1 gs 20 0 10 10 re f \
                   /G2 gs 30 0 10 10 re f /G3 gs /Gr cs 1 scn 40 0 10 10 re f /Go cs 1 scn \
                   50 0 10 10 re f /G4 gs /Si cs 1 scn 60 0 10 10 re f /G5 gs /Ti cs 1 scn \
                   70 0 10 10 re f /G6 gs 80 0 10 10 re f /G7 gs /Le cs 1 scn 90 0 10 10 re f \
                   /G8 gs /Co cs 1 scn 100 0 10 10 re f /G9 gs /Zi cs 1 scn 110 0 10 10 re f";
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources {resources} \
             /Contents 5 0 R >>"
        )
        .into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 6 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        stream("", b"0 0 0 1 k 0 0 10 10 re f"),
        stream(
            "/FunctionType 4 /Domain [-1 1 -1 1] /Range [-1 1]",
            b"{ dup mul exch dup mul add 1 exch sub }",
        ),
        threshold(),
        threshold(),
    ];
    assemble(&objects, "")
}


pub const SOURCED_ORDER: [&str; 7] = [
    "Cyan",
    "Magenta",
    "Black",
    "Yellow",
    "PANTONE 485 C",
    "Die cut",
    "White",
];






pub fn sourced_values() -> FileValues {
    let place = |name: &str| Reading::Place {
        place: SOURCED_ORDER
            .iter()
            .position(|n| *n == name)
            .map_or(0, |at| u32::try_from(at + 1).unwrap_or(u32::MAX)),
        count: 7,
        origin: Origin::Intent,
    };
    let solidity = |value: f64| Reading::Solidity {
        value,
        from: HintFrom::Ink,
        origin: Origin::Intent,
    };
    let mut inks = BTreeMap::new();
    for name in SOURCED_ORDER {
        let (kind, mut readings) = match name {
            "White" => (
                Applied::Applied((FileKind::Opaque, 255)),
                vec![solidity(1.0)],
            ),
            "PANTONE 485 C" => (
                Applied::Applied((FileKind::Opaque, 179)),
                vec![solidity(0.7)],
            ),
            "Die cut" => (
                Applied::Applied((FileKind::Technical, 255)),
                vec![Reading::InkList {
                    attribute: "technical".to_string(),
                }],
            ),
            _ => (Applied::Absent, Vec::new()),
        };
        readings.push(place(name));
        let method = match name {
            "Cyan" => Some("OffsetLithography".to_string()),
            "PANTONE 485 C" => Some("Flexography".to_string()),
            _ => None,
        };
        inks.insert(
            name.to_string(),
            FileInk {
                kind,
                readings,
                method,
            },
        );
    }
    FileValues {
        inks,
        order: FileOrder {
            order: Applied::Applied(SOURCED_ORDER.map(String::from).to_vec()),
            named: SOURCED_ORDER.map(String::from).into(),
        },
        notes: Vec::new(),
    }
}



pub fn sourced_screens() -> Screens {
    let lines = |angle: f64, dot: &str| ScreenLabel::Lines {
        ruling: if dot == "C" { 150.0 } else { 120.0 },
        angle,
        dot: Some(Dot::Name(dot.into())),
    };
    let mut screens = Screens::default();
    for (ink, labels) in [
        ("Cyan", vec![ScreenLabel::Default, lines(15.0, "XR1")]),
        ("Magenta", vec![ScreenLabel::Default]),
        ("Black", vec![ScreenLabel::Default, lines(45.0, "XR1")]),
        ("Yellow", vec![ScreenLabel::Default]),
        ("White", vec![lines(45.0, "C")]),
    ] {
        for label in labels {
            screens.add(2, ink, label);
        }
    }
    screens
}

/// Two pages of 200 × 200 points carrying `marker` in every text a person's file may hold:
/// page 1 fills a square in the Separation `<marker>Ink` (alternate
/// DeviceCMYK, to `[0 1 1 0]`) inside the optional content group `(<marker> layer)`; page 2 a
/// DeviceCMYK square; `/Info` `/Title (<marker> title)`. `marker` is letters and digits.
pub fn marked_pdf(marker: &str) -> Vec<u8> {
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R] /D << /Order [7 0 R] /ON [7 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /ColorSpace \
             << /CS0 {} >> /Properties << /OC0 7 0 R >> >> /Contents 4 0 R >>",
            separation(&format!("{marker}Ink"), [0.0, 1.0, 1.0, 0.0])
        )
        .into_bytes(),
        stream("", b"/OC /OC0 BDC /CS0 cs 1 scn 20 20 120 120 re f EMC"),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 6 0 R >>"
            .to_vec(),
        stream("", b"0 0 0 1 k 50 50 100 100 re f"),
        format!("<< /Type /OCG /Name ({marker} layer) >>").into_bytes(),
        format!("<< /Title ({marker} title) >>").into_bytes(),
    ];
    assemble(&objects, " /Info 8 0 R")
}







pub fn curve_file(points: &[[f64; 2]], plates: &[f64], version: u8) -> Vec<u8> {
    const AT: i32 = 0x240;
    let int = |v: f64| (v * 100.0).round() as i32;
    let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    let mut bytes = [0xCC, 0xCF, 0xCB, 0xC0].to_vec();
    bytes.resize(0x1FF, 0);
    bytes.push(version);
    let plates_at = AT + 8 * count(points.len());
    let heads = [
        AT,
        count(points.len()),
        10_000,
        plates_at,
        count(plates.len()),
        10_000,
    ];
    bytes.extend(heads.into_iter().flat_map(i32::to_be_bytes));
    bytes.resize(AT as usize, 0);
    for v in points.iter().flatten().chain(plates) {
        bytes.extend_from_slice(&int(*v).to_be_bytes());
    }
    bytes
}

/// The points of the made curve file, nobody's press, with both ends.
pub const MADE_POINTS: [[f64; 2]; 7] = [
    [0.0, 0.0],
    [12.4, 17.85],
    [33.25, 37.6],
    [52.7, 54.15],
    [71.3, 70.05],
    [86.5, 79.9],
    [100.0, 100.0],
];




pub fn made_curve(version: u8) -> Vec<u8> {
    const BY: [[f64; 2]; 7] = [
        [3.0, 2.1],
        [5.0, 3.45],
        [10.0, 7.05],
        [20.0, 15.2],
        [50.0, 48.3],
        [75.0, 79.15],
        [100.0, 100.0],
    ];
    let plate = |step: u32| {
        let x = f64::from(step) * 100.0 / 255.0;
        let between = BY
            .windows(2)
            .find(|pair| matches!(pair, [_, [x1, _]] if *x1 >= x));
        match (step, between) {
            (8.., Some([[x0, y0], [x1, y1]])) => y0 + (y1 - y0) * (x - x0) / (x1 - x0),
            _ => 0.0,
        }
    };
    let plates = (0..256).map(plate).collect::<Vec<f64>>();
    curve_file(&MADE_POINTS, &plates, version)
}


pub const CSV_POINTS: [[f64; 2]; 8] = [
    [1.0, 3.0],
    [2.0, 6.0],
    [3.0, 8.0],
    [5.0, 12.0],
    [10.0, 20.0],
    [25.0, 42.0],
    [50.0, 70.0],
    [75.0, 90.0],
];

/// The made CSV: [`CSV_POINTS`], a heading, `;` between the two percents.
pub fn made_csv() -> Vec<u8> {
    let lines = CSV_POINTS.map(|[x, y]| format!("{x};{y}\n"));
    format!("In the file;On the print\n{}", lines.concat()).into_bytes()
}

/// A curve file of the `.acv` form, written by our own reading of the published table:
/// 2-byte integers, the high byte first: the
/// version, the number of curves, then of each the number of its points and the points, the output
/// before the input. `curves` hold them as (input, output).
pub fn acv_file(version: u16, curves: &[&[[u16; 2]]]) -> Vec<u8> {
    let count = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let mut numbers = vec![version, count(curves.len())];
    for curve in curves {
        numbers.push(count(curve.len()));
        numbers.extend(curve.iter().flat_map(|[input, output]| [*output, *input]));
    }
    numbers.into_iter().flat_map(u16::to_be_bytes).collect()
}

/// A curve of an `.acv` file that changes nothing.
pub const ACV_UNTOUCHED: &[[u16; 2]] = &[[0, 0], [255, 255]];

/// The curves of the made `.acv` file, nobody's press, as (input, output): the common
/// one, then those of Cyan, Magenta, Yellow and Black. Each ink's has a point whose output is the
/// input of a point of the common curve, 195. The common curve prints nothing up to ink 10 of 255,
/// Yellow's own nothing up to 15; Cyan and Yellow come out lighter, Magenta and Black stronger.
pub const MADE_ACV: [&[[u16; 2]]; 5] = [
    &[[0, 0], [100, 40], [195, 215], [245, 255]],
    &[[0, 0], [155, 195], [255, 255]],
    &[[0, 0], [205, 195], [255, 255]],
    &[[0, 0], [120, 195], [240, 255]],
    &[[0, 0], [225, 195], [255, 255]],
];

/// The made `.acv` file of `version`: [`MADE_ACV`].
pub fn made_acv(version: u16) -> Vec<u8> {
    acv_file(version, &MADE_ACV)
}

/// A curve file of the `.amp` form: tables of
/// 256 bytes one after another, no header; byte *v* of a table is the output for the value *v*.
pub fn amp_file(tables: &[[u8; 256]]) -> Vec<u8> {
    tables.concat()
}

/// A table of an `.amp` file that changes nothing.
pub fn amp_untouched() -> [u8; 256] {
    std::array::from_fn(|value| value as u8)
}

/// The tables of the made `.amp` file, nobody's press: the common one, then those of
/// Cyan, Magenta, Yellow and Black. The common one prints a value up to 240 as it is and nothing
/// above it: a jump from ink 15 of 255 to none. Cyan's makes more ink, v² / 255; Magenta's less,
/// 255 − (255 − v)² / 255; Yellow's does not rise, the values 120 to 140 turned over; Black's
/// changes nothing. Divisions drop the rest.
pub fn made_amp_tables() -> [[u8; 256]; 5] {
    let table = |of: fn(u32) -> u32| std::array::from_fn(|value| of(value as u32) as u8);
    [
        table(|v| if v > 240 { 255 } else { v }),
        table(|v| v * v / 255),
        table(|v| 255 - (255 - v) * (255 - v) / 255),
        table(|v| if (120..=140).contains(&v) { 260 - v } else { v }),
        amp_untouched(),
    ]
}

/// The made `.amp` file: [`made_amp_tables`].
pub fn made_amp() -> Vec<u8> {
    amp_file(&made_amp_tables())
}


pub const EDGES_TEXT: &str = "nox fruit sugar 12 g, mixed juice, x-height";
/// The font size of [`edges_pdf`]'s text: an x-height of 1.2 mm (3.4016 pt) by Helvetica's
/// x-height of 0.523 em, as `edges.ps` scales it.
pub const EDGES_SIZE: f64 = 3.4016 / 0.523;
/// [`edges_pdf`]'s page 1: its size, and where it puts what is measured (default user space, the
/// baselines' y and the text's x).
pub const EDGES_PAGE: [f64; 2] = [170.0, 200.0];
/// The baselines: the black text, the 10 % tint, the black and the white text over the picture,
/// the M+Y text over the Cyan panel, the lone "x", the layer's line.
pub const EDGES_BLACK: [f64; 2] = [10.0, 100.0];
pub const EDGES_TINT: [f64; 2] = [10.0, 85.0];
pub const EDGES_ON_PICTURE: [f64; 2] = [14.0, 55.0];
pub const EDGES_WHITE: [f64; 2] = [14.0, 46.0];
pub const EDGES_MY: [f64; 2] = [14.0, 120.0];
pub const EDGES_X: [f64; 2] = [12.0, 145.0];
pub const EDGES_LAYER: [f64; 2] = [10.0, 170.0];
/// The picture `[x0, y0, x1, y1]`, the Cyan panel, the two fades (the second the steep one).
pub const EDGES_PICTURE: [f64; 4] = [10.0, 40.0, 150.0, 70.0];
pub const EDGES_PANEL: [f64; 4] = [10.0, 115.0, 160.0, 135.0];
pub const EDGES_FADES: [[f64; 4]; 2] = [[10.0, 10.0, 150.0, 30.0], [120.0, 160.0, 160.0, 190.0]];
/// The level rule of 0.04 mm, round joins: its ends' x, its y, its width in points.
pub const EDGES_RULE: ([f64; 2], f64, f64) = ([30.0, 130.0], 150.0, 0.04 / 25.4 * 72.0);
/// The disc filled by four Béziers joined at 45°, 135°, 225° and 315°: its center and radius.
pub const EDGES_DISC: ([f64; 2], f64) = ([150.0, 150.0], 5.0);
/// Page 2's size and the turn of page 1 on it about its middle, degrees counterclockwise.
pub const EDGES_TURNED: ([f64; 2], f64) = ([260.0, 270.0], 24.0);
/// The OCG of the layer's line, by `[number, generation]`.
pub const EDGES_GROUP: [u32; 2] = [10, 0];

/// The page 1 of [`edges_pdf`] turned by `degrees` about its middle and set on a page of `size`,
/// as a matrix of default user space `[a, b, c, d, e, f]`.
pub fn edges_turn(size: [f64; 2], degrees: f64) -> [f64; 6] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [w, h] = EDGES_PAGE;
    let (mx, my) = (w / 2.0, h / 2.0);
    let e = size[0] / 2.0 - (cos * mx - sin * my);
    let f = size[1] / 2.0 - (sin * mx + cos * my);
    [cos, sin, -sin, cos, e, f]
}









pub fn edges_pdf() -> Vec<u8> {
    let line = |gray: &str, [x, y]: [f64; 2], text: &str| {
        format!("BT /F1 {EDGES_SIZE} Tf {gray} {x} {y} Td ({text}) Tj ET\n")
    };
    let short = "nox fruit sugar 12 g, mixed";
    let mut content = String::new();
    let [x0, y0, x1, y1] = EDGES_FADES[0];
    content.push_str(&format!(
        "q {x0} {y0} {} {} re W n /Sh1 sh Q\n",
        x1 - x0,
        y1 - y0
    ));
    let [x0, y0, x1, y1] = EDGES_PICTURE;
    content.push_str(&format!(
        "q {} 0 0 {} {x0} {y0} cm /Im1 Do Q\n",
        x1 - x0,
        y1 - y0
    ));
    content.push_str(&line("0 g", EDGES_ON_PICTURE, short));
    content.push_str(&line("1 g", EDGES_WHITE, short));
    content.push_str(&line("0.9 g", EDGES_TINT, EDGES_TEXT));
    content.push_str(&line("0 g", EDGES_BLACK, EDGES_TEXT));
    let [x0, y0, x1, y1] = EDGES_PANEL;
    content.push_str(&format!(
        "q /GS1 gs 0.3 0 0 0 k {x0} {y0} {} {} re f {}Q\n",
        x1 - x0,
        y1 - y0,
        line("0 1 1 0 k", EDGES_MY, EDGES_TEXT)
    ));
    content.push_str(&line("0 g", EDGES_X, "x"));
    let ([from, to], y, width) = EDGES_RULE;
    content.push_str(&format!(
        "q 0 G 1 j {width} w {from} {y} m {to} {y} l S Q\n"
    ));
    let ([cx, cy], r) = EDGES_DISC;
    let k = 4.0 / 3.0 * (std::f64::consts::PI / 8.0).tan() * r;
    let at = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        ([cx + r * cos, cy + r * sin], [-sin, cos])
    };
    let (start, _) = at(-45.0);
    let mut disc = format!("q 0 g {} {} m", start[0], start[1]);
    for from in [-45.0, 45.0, 135.0, 225.0] {
        let (p0, t0) = at(from);
        let (p3, t3) = at(from + 90.0);
        let (c1, c2) = (
            [p0[0] + k * t0[0], p0[1] + k * t0[1]],
            [p3[0] - k * t3[0], p3[1] - k * t3[1]],
        );
        disc.push_str(&format!(
            " {} {} {} {} {} {} c",
            c1[0], c1[1], c2[0], c2[1], p3[0], p3[1]
        ));
    }
    content.push_str(&disc);
    content.push_str(" f Q\n");
    let [x0, y0, x1, y1] = EDGES_FADES[1];
    content.push_str(&format!(
        "q {x0} {y0} {} {} re W n /Sh2 sh Q\n",
        x1 - x0,
        y1 - y0
    ));
    content.push_str("/OC /L1 BDC ");
    content.push_str(&line("0 g", EDGES_LAYER, "nox fruit sugar 12 g"));
    content.push_str("EMC\n");
    // The picture's samples: a grain over a ramp along x, as `edges.ps` draws it (seed 7).
    let mut seed: u32 = 7;
    let mut samples = Vec::with_capacity(280 * 60);
    for _row in 0..60 {
        for column in 0..280 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let grain = f64::from((seed >> 16) % 1000) / 1000.0 * 0.10;
            let gray = grain + 0.55 + f64::from(column) / 280.0 * 0.2;
            samples.push((gray * 255.0).round() as u8);
        }
    }
    let resources = "<< /Font << /F1 8 0 R >> /XObject << /Im1 9 0 R >> /Shading << /Sh1 11 0 R \
                     /Sh2 12 0 R >> /ExtGState << /GS1 << /Type /ExtGState /OP true /op true \
                     /OPM 1 >> >> /Properties << /L1 10 0 R >> >>";
    let [w, h] = EDGES_PAGE;
    let ([tw, th], degrees) = EDGES_TURNED;
    let [a, b, c, d, e, f] = edges_turn([tw, th], degrees);
    let turned = format!("q {a} {b} {c} {d} {e} {f} cm /P1 Do Q");
    let [fx0, fy0, _, fy1] = EDGES_FADES[0];
    let [_, sy0, _, sy1] = EDGES_FADES[1];
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [10 0 R] /D << /Order [10 0 R] \
>> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources {resources} \
             /Contents 6 0 R >>"
        )
        .into_bytes(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {tw} {th}] /Resources << /XObject << \
             /P1 7 0 R >> >> /Contents 13 0 R >>"
        )
        .into_bytes(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Rotate 90 /Resources \
             {resources} /Contents 6 0 R >>"
        )
        .into_bytes(),
        stream("", content.as_bytes()),
        stream(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 {w} {h}] /Resources {resources}"),
            content.as_bytes(),
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream(
            "/Type /XObject /Subtype /Image /Width 280 /Height 60 /ColorSpace /DeviceGray \
             /BitsPerComponent 8",
            &samples,
        ),
        b"<< /Type /OCG /Name (Line) >>".to_vec(),
        format!(
            "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [{fx0} {fy0} {fx0} {fy1}] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0.2] /C1 [0.8] /N 1 >> >>"
        )
        .into_bytes(),
        format!(
            "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 {sy0} 0 {sy1}] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> >>"
        )
        .into_bytes(),
        stream("", turned.as_bytes()),
    ];
    assemble(&objects, "")
}

/// [`snaps_pdf`]'s page and what is on it, default user space. Not square, and no two insets of the
/// trim box equal, so no turn and no mirror lays the boxes on themselves.
pub const SNAPS_PAGE: [f64; 2] = [210.0, 180.0];
/// How far the trim box stands inside the page: left, top, right, bottom.
pub const SNAPS_INSET: [f64; 4] = [10.0, 14.0, 20.0, 30.0];
/// The level crease, black, 1 wide, dashed 6 on 4 off: its ends' x, its y.
pub const SNAPS_CREASE: ([f64; 2], f64) = ([17.0, 180.0], 120.0);
/// The two upright lines, magenta, 1 wide, 40 mm apart: their x, their ends' y.
pub const SNAPS_UPRIGHT: ([f64; 2], [f64; 2]) = ([40.0, 40.0 + 40.0 / 25.4 * 72.0], [50.0, 150.0]);
/// The level cyan stroke seen as a bar: its ends' x, its y, its width.
pub const SNAPS_WIDE: ([f64; 2], f64, f64) = ([70.0, 120.0], 80.0, 12.0);
/// The filled black disc: its center and radius; its path begins at its rightmost point.
pub const SNAPS_DISC: ([f64; 2], f64) = ([80.0, 50.0], 8.0);

/// The page an end of a measure snaps on.
pub fn snaps_pdf() -> Vec<u8> {
    let [w, h] = SNAPS_PAGE;
    let [left, top, right, bottom] = SNAPS_INSET;
    let ([x0, x1], y) = SNAPS_CREASE;
    let mut content = format!("q 0 0 0 1 K 1 w [6 4] 0 d {x0} {y} m {x1} {y} l S Q\n");
    let (xs, [y0, y1]) = SNAPS_UPRIGHT;
    for x in xs {
        content.push_str(&format!("q 0 1 0 0 K 1 w {x} {y0} m {x} {y1} l S Q\n"));
    }
    let ([x0, x1], y, wide) = SNAPS_WIDE;
    content.push_str(&format!("q 1 0 0 0 K {wide} w {x0} {y} m {x1} {y} l S Q\n"));
    let ([cx, cy], r) = SNAPS_DISC;
    // A quarter turn by one Bézier.
    let k = 4.0 / 3.0 * (std::f64::consts::PI / 8.0).tan() * r;
    content.push_str(&format!("q 0 0 0 1 k {} {cy} m", cx + r));
    for [ux, uy] in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
        let (vx, vy) = (-uy, ux);
        content.push_str(&format!(
            " {} {} {} {} {} {} c",
            cx + r * ux + k * vx,
            cy + r * uy + k * vy,
            cx + r * vx + k * ux,
            cy + r * vy + k * uy,
            cx + r * vx,
            cy + r * vy
        ));
    }
    content.push_str(" h f Q\n");
    let trim = [left, bottom, w - right, h - top].map(|side| side.to_string());
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /TrimBox [{}] /Resources << >> \
             /Contents 4 0 R >>",
            trim.join(" ")
        )
        .into_bytes(),
        stream("", content.as_bytes()),
    ];
    assemble(&objects, "")
}

/// The page of the Size Gauge's readout, MediaBox
/// `[0 0 200 160]`, `/Rotate 90`, in Helvetica, not embedded, in drawing order: "Type" at `Tf 4`
/// under `cm 2 0 0 2` with `Tz 50` (8 pt high, 4 wide), its origin at [`LETTERS_TYPE`] in default
/// user space; "slant" at 8 pt turned 30° counterclockwise by `Tm` from [`LETTERS_SLANT`]; a black
/// square with "hidden" in mode 3 (`3 Tr`) over it; a 10 pt "under" from [`LETTERS_UNDER`] and a
/// 6 pt "on top" drawn over its end, from [`LETTERS_ON_TOP`].
pub fn letters_pdf() -> Vec<u8> {
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let [tx, ty] = LETTERS_TYPE;
    let [sx, sy] = LETTERS_SLANT;
    let [ux, uy] = LETTERS_UNDER;
    let [ox, oy] = LETTERS_ON_TOP;
    let content = format!(
        "q 2 0 0 2 0 0 cm BT /F1 4 Tf 50 Tz {} {} Td (Type) Tj ET Q\n\
         BT /F1 8 Tf {cos} {sin} {} {cos} {sx} {sy} Tm (slant) Tj ET\n\
         q 0 g 120 100 60 30 re f Q\n\
         q BT 3 Tr /F1 10 Tf 125 110 Td (hidden) Tj ET Q\n\
         BT /F1 10 Tf {ux} {uy} Td (under) Tj ET\n\
         BT /F1 6 Tf {ox} {oy} Td (on top) Tj ET\n",
        tx / 2.0,
        ty / 2.0,
        -sin,
    );
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] /Rotate 90 \
          /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    assemble(&objects, "")
}

/// The origin of "Type" in [`letters_pdf`], default user space.
pub const LETTERS_TYPE: [f64; 2] = [20.0, 40.0];
/// The origin of "slant" in [`letters_pdf`].
pub const LETTERS_SLANT: [f64; 2] = [100.0, 40.0];
/// The origin of "under" in [`letters_pdf`].
pub const LETTERS_UNDER: [f64; 2] = [20.0, 120.0];
/// The origin of "on top" in [`letters_pdf`], over the end of "under".
pub const LETTERS_ON_TOP: [f64; 2] = [38.0, 121.0];

/// Text under and over white boxes, MediaBox `[0 0 200 160]`, in
/// Helvetica, not embedded, in drawing order: a 10 pt "old", a box over all of it, a 6 pt "new"
/// over the box; "left mid right" at 8 pt in one show, a box over "mid" ([`HIDDEN_LETTERS_BOX`]);
/// an 8 pt "half", a box over its lower half.
pub fn hidden_letters_pdf() -> Vec<u8> {
    let [from, to] = HIDDEN_LETTERS_BOX;
    let content = format!(
        "BT /F1 10 Tf 20 120 Td (old) Tj ET\n\
         q 1 g 15 115 40 20 re f Q\n\
         BT /F1 6 Tf 22 121 Td (new) Tj ET\n\
         BT /F1 8 Tf 20 80 Td (left mid right) Tj ET\n\
         q 1 g {from} 75 {} 15 re f Q\n\
         BT /F1 8 Tf 20 40 Td (half) Tj ET\n\
         q 1 g 15 35 40 7.5 re f Q\n",
        to - from,
    );
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] \
          /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    assemble(&objects, "")
}

/// The left and the right side of the white box over "mid" in [`hidden_letters_pdf`], within the
/// spaces around it (the widths of Helvetica).
pub const HIDDEN_LETTERS_BOX: [f64; 2] = [31.8, 46.9];

/// Text in two embedded fonts whose heights are known,
/// MediaBox `[0 0 200 100]`, at 10 pt: "xH" ([`HEIGHTS_BOTH`]) in one with both letters, "xx"
/// ([`HEIGHTS_X`]) in one with "x" alone. The descriptor of each claims a `/CapHeight` of 650. Each font is
/// a simple TrueType one made here ([`boxes_font`]), "x" 500 high and "H" 700 in an em of 1000.
pub fn heights_pdf() -> Vec<u8> {
    let content = format!(
        "BT /F1 10 Tf {} {} Td (xH) Tj ET\nBT /F2 10 Tf {} {} Td (xx) Tj ET\n",
        HEIGHTS_BOTH[0], HEIGHTS_BOTH[1], HEIGHTS_X[0], HEIGHTS_X[1],
    );
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] \
          /Resources << /Font << /F1 5 0 R /F2 8 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream("", content.as_bytes()),
    ];
    let (x, capital) = ((b'x', 500), (b'H', 700));
    let widths = vec!["500"; usize::from(b'x' - b'H') + 1].join(" ");
    for (name, letters) in [("Both", &[capital, x][..]), ("Small", &[x])] {
        let at = objects.len() + 1;
        let program = boxes_font(letters);
        objects.extend([
            format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /Encoding /WinAnsiEncoding \
                 /FirstChar {} /LastChar {} /Widths [{widths}] /FontDescriptor {} 0 R >>",
                b'H',
                b'x',
                at + 1,
            )
            .into_bytes(),
            format!(
                "<< /Type /FontDescriptor /FontName /{name} /Flags 32 /FontBBox [0 0 500 700] \
                 /ItalicAngle 0 /Ascent 700 /Descent 0 /CapHeight 650 /StemV 80 \
                 /FontFile2 {} 0 R >>",
                at + 2,
            )
            .into_bytes(),
            stream(&format!("/Length1 {}", program.len()), &program),
        ]);
    }
    assemble(&objects, "")
}

/// The origins of "xH" and of "xx" in [`heights_pdf`].
pub const HEIGHTS_BOTH: [f64; 2] = [20.0, 60.0];
pub const HEIGHTS_X: [f64; 2] = [20.0, 20.0];

/// A TrueType program of 1000 units per em with the tables a PDF asks of one (ISO 32000-2:2020,
/// Table 124) and a (3, 1) `cmap`: glyph 0 empty, then each of `letters`, a character in ascending order
/// and its height, as a straight box 400 wide on the baseline; every advance 500.
fn boxes_font(letters: &[(u8, i16)]) -> Vec<u8> {
    let words = |words: &[i32]| -> Vec<u8> {
        (words.iter())
            .flat_map(|word| (*word as u16).to_be_bytes())
            .collect()
    };
    let longs =
        |longs: &[u32]| -> Vec<u8> { longs.iter().flat_map(|long| long.to_be_bytes()).collect() };
    let count = letters.len() as i32;
    let (mut glyf, mut loca) = (Vec::new(), vec![0, 0]);
    for (_, high) in letters {
        let high = i32::from(*high);
        // One contour of four points, its box, no instructions; every point on the curve, its
        // coordinates as words from the point before.
        glyf.extend(words(&[1, 50, 0, 450, high, 3, 0]));
        glyf.extend([1u8; 4]);
        glyf.extend(words(&[50, 0, 400, 0, 0, high, 0, -high]));
        loca.push(glyf.len() as u32);
    }
    let segments = 2 * (count + 1);
    let ends: Vec<i32> = (letters.iter())
        .map(|(letter, _)| i32::from(*letter))
        .chain([0xffff])
        .collect();
    let mut deltas: Vec<i32> = (ends.iter().zip(1..))
        .map(|(letter, glyph)| glyph - letter)
        .collect();
    // The last segment gives glyph 0.
    if let Some(last) = deltas.last_mut() {
        *last = 1;
    }
    let power = 2 << (count + 1).ilog2();
    let mut map = words(&[0, 1, 3, 1, 0, 12]);
    map.extend(words(&[4, 16 + 4 * segments, 0, segments]));
    map.extend(words(&[
        power,
        (count + 1).ilog2() as i32,
        segments - power,
    ]));
    map.extend(words(&ends));
    map.extend(words(&[0]));
    map.extend(words(&ends));
    map.extend(words(&deltas));
    map.extend(words(&vec![0; ends.len()]));
    let mut head = longs(&[0x10000, 0x10000, 0, 0x5f0f_3cf5]);
    head.extend(words(&[0, 1000, 0, 0, 0, 0, 0, 0, 0, 0]));
    head.extend(words(&[0, 0, 450, 700, 0, 8, 2, 1, 0]));
    let mut hhea = longs(&[0x10000]);
    hhea.extend(words(&[700, 0, 0, 500, 0, 0, 450, 1]));
    hhea.extend(words(&[0, 0, 0, 0, 0, 0, 0, count + 1]));
    let mut maxp = longs(&[0x10000]);
    maxp.extend(words(&[count + 1, 4, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]));
    let mut hmtx = words(&[500, 0]);
    letters.iter().for_each(|_| hmtx.extend(words(&[500, 50])));
    let tables: [(&[u8; 4], Vec<u8>); 7] = [
        (b"cmap", map),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", longs(&loca)),
        (b"maxp", maxp),
    ];
    let mut out = longs(&[0x10000]);
    out.extend(words(&[7, 64, 2, 48]));
    let mut body = Vec::new();
    for (tag, mut table) in tables {
        let length = table.len() as u32;
        table.resize(table.len().next_multiple_of(4), 0);
        let sum = (table.as_chunks::<4>().0.iter())
            .map(|four| u32::from_be_bytes(*four))
            .fold(0, u32::wrapping_add);
        out.extend(tag);
        out.extend(longs(&[sum, (12 + 7 * 16 + body.len()) as u32, length]));
        body.extend(table);
    }
    out.extend(body);
    out
}

/// The keys of a layout program's data that [`layout_pdf`] writes, by our own names: the caller
/// gives the format's literal keys, so this crate holds none of them.
#[derive(Clone, Copy, Debug)]
pub struct LayoutKeys<'a> {
    /// The `/PieceInfo` key and its data dictionary's key.
    pub layout: &'a str,
    pub data: &'a str,
    pub class: &'a str,
    pub content_flag: &'a str,
    /// The parameters and their name (the content name).
    pub param: &'a str,
    pub param_name: &'a str,
    /// The item data; in it the graphic's trim size and margins, and the station's properties.
    pub item: &'a str,
    pub graphic: &'a str,
    pub trim_size: &'a str,
    pub margins: &'a str,
    pub editor: &'a str,
    pub properties: &'a str,
    pub name: &'a str,
    pub alias: &'a str,
    pub die_shape: &'a str,
    /// The die shape that is the trim size.
    pub die_trim: &'a str,
    pub bleed: &'a str,
    pub page: &'a str,
    pub time_stamp: &'a str,
    pub object_name: &'a str,
    /// The native export's grid data and its count; its link and the link's address.
    pub grid: &'a str,
    pub count: &'a str,
    pub link: &'a str,
    pub address: &'a str,
}

/// [`layout_pdf`]'s file and its forms' objects by the names its documentation gives them.
pub struct LayoutSheet {
    pub bytes: Vec<u8>,
    pub forms: Vec<(&'static str, [u32; 2])>,
}

impl LayoutSheet {
    /// The object of the form named `name`; `[0, 0]` for a name it does not have.
    pub fn id(&self, name: &str) -> [u32; 2] {
        (self.forms.iter())
            .find(|(n, _)| *n == name)
            .map_or([0, 0], |(_, id)| *id)
    }
}

/// The deepest chain of [`layout_pdf`]'s page 2, in forms.
pub const LAYOUT_CHAIN: usize = 70;

/// A form of [`layout_pdf`]: its name, `/BBox`, `/PieceInfo` entries (empty: none) and the forms
/// its content places, by name and matrix; a form that places none paints its box in black.
type LayoutForm = (&'static str, [f64; 4], String, Places);

/// Forms placed, by name and matrix.
type Places = Vec<(&'static str, [f64; 6])>;

/// A translation by `(x, y)`.
fn shift(x: f64, y: f64) -> [f64; 6] {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

///
/// 1. 1000 × 800 points, with data. The page paints a group form `group_two` at (500, 100), a
///    content form with no item `loose` at (700, 700), a mark `mark` at (20, 20), an item
///    `block` at (50, 450), `group_two` again at (500, 450), `mark` again at (900, 770).
///    `block` (item, name `Block one`) places its content `block_content` (content name
///    `Block content`), which places a bare wrapper `stagger_wrapper` at (20, 20) and an item
///    `column_group` at (20, 100). `stagger_wrapper` places `stagger` (30 × 20) at (120, 15),
///    (0, 0), (40, 15), (80, 0). `column_group` (item, the native grid count `[1 3]`) places
///    its content `column_group_content`, which places three items of one content name
///    `Column label`, named `Column 1` to `Column 3` (`k1`, `k2`, `k3`, 60 × 40, their objects
///    in the order k3, k1, k2, painted k2, k3, k1): k2 turned a quarter by `[0 1 -1 0 60 70]`, k3
///    at (10, 10), k1 at (10, 130); each places the content `column_content`; each has the
///    integer bleed 3 and the die shape `Ellipse`. `group_two` (object name `Second group`, item
///    data with no properties) places the station `station` (50 × 30) six times, column by column
///    from the bottom: (10, 10), (10, 55), (75, 10), (75, 55), (140, 10), (140, 55). `station`:
///    name `Label one`, alias `L`, content name `Station L`, trim size `[f#10.583333 f#17.638889]`,
///    margins `[f#6.4375 f#2.75 f#-3.8125 f#.625]`, bleed `f#2.75`, the die shape of the trim size, page 1,
///    time stamp -12345, the native link `../art/label%20one.pdf`; it places its content
///    `station_content`, which places the artwork `art`.
/// 2. 400 × 400 points, broken data: `broken` with every property of a wrong type at (10, 10),
///    an item with no properties `bare_item` at (60, 10), an item whose name is 1,500 bytes
///    `long_name` at (110, 10), a chain of [`LAYOUT_CHAIN`] bare forms each placing the next
///    `chain` (its first) at (200, 200), a wrapper with only the grid count `[2 2]` `counted`
///    at (10, 300) placing `cell` as `wrapper` does on page 3.
/// 3. 400 × 400 points, no data: a wrapper `wrapper` at (10, 10) placing `cell` (20 × 20) at
///    (80, 40), (0, 0), (40, 40), (80, 0), (0, 40), (40, 0); a form placed alone `alone` at
///    (200, 200).
pub fn layout_pdf(k: &LayoutKeys<'_>) -> LayoutSheet {
    let entry = |key: &str, private: String| {
        format!(
            "/{key} << /LastModified (D:20261220093000Z) /{d} << {private} >> >>",
            d = k.data
        )
    };
    let classic = |private: String| entry(k.layout, private);
    let content = |name: &str| {
        let param = match name {
            "" => String::new(),
            name => format!("/{p} << /{n} ({name}) >>", p = k.param, n = k.param_name),
        };
        classic(format!(
            "/{c} (form) /{f} 0 {param}",
            c = k.class,
            f = k.content_flag
        ))
    };
    let item = |inner: &str, param: &str| {
        classic(format!(
            "/{c} (form) /{i} << {inner} >> {param}",
            c = k.class,
            i = k.item
        ))
    };
    let props = |entries: String| {
        format!(
            "/{e} << /{p} << {entries} >> >>",
            e = k.editor,
            p = k.properties
        )
    };
    let station_props = format!(
        "/{g} << /{t} [(f#10.583333) (f#17.638889)] /{m} [(f#6.4375) (f#2.75) (f#-3.8125) (f#.625)] >> {props}",
        g = k.graphic,
        t = k.trim_size,
        m = k.margins,
        props = props(format!(
            "/{n} (Label one) /{a} (L) /{d} ({trim}) /{b} (f#2.75) /{pg} 1 /{ts} -12345",
            n = k.name,
            a = k.alias,
            d = k.die_shape,
            trim = k.die_trim,
            b = k.bleed,
            pg = k.page,
            ts = k.time_stamp,
        ))
    );
    let param = |name: &str| format!("/{p} << /{n} ({name}) >>", p = k.param, n = k.param_name);
    let column = |n: u32| {
        item(
            &props(format!(
                "/{name} (Column {n}) /{d} (Ellipse) /{b} 3",
                name = k.name,
                d = k.die_shape,
                b = k.bleed
            )),
            &param("Column label"),
        )
    };
    let link = entry(
        k.link,
        format!("/{a} (../art/label%20one.pdf)", a = k.address),
    );
    let grid = entry(k.grid, format!("/{c} [1 3]", c = k.count));
    let quarter = [0.0, 1.0, -1.0, 0.0, 60.0, 70.0];
    let mut forms: Vec<LayoutForm> = vec![
        ("mark", [0.0, 0.0, 10.0, 10.0], String::new(), vec![]),
        ("art", [0.0, 0.0, 50.0, 30.0], String::new(), vec![]),
        (
            "station_content",
            [0.0, 0.0, 50.0, 30.0],
            content(""),
            vec![("art", shift(0.0, 0.0))],
        ),
        (
            "station",
            [0.0, 0.0, 50.0, 30.0],
            format!("{} {link}", item(&station_props, &param("Station L"))),
            vec![("station_content", shift(0.0, 0.0))],
        ),
        (
            "group_two",
            [0.0, 0.0, 200.0, 100.0],
            classic(format!(
                "/{c} (cmba) /{o} (Second group) /{i} << >>",
                c = k.class,
                o = k.object_name,
                i = k.item
            )),
            [
                (10.0, 10.0),
                (10.0, 55.0),
                (75.0, 10.0),
                (75.0, 55.0),
                (140.0, 10.0),
                (140.0, 55.0),
            ]
            .map(|(x, y)| ("station", shift(x, y)))
            .to_vec(),
        ),
        (
            "column_content",
            [0.0, 0.0, 60.0, 40.0],
            content(""),
            vec![],
        ),
        (
            "k3",
            [0.0, 0.0, 60.0, 40.0],
            column(3),
            vec![("column_content", shift(0.0, 0.0))],
        ),
        (
            "k1",
            [0.0, 0.0, 60.0, 40.0],
            column(1),
            vec![("column_content", shift(0.0, 0.0))],
        ),
        (
            "k2",
            [0.0, 0.0, 60.0, 40.0],
            column(2),
            vec![("column_content", shift(0.0, 0.0))],
        ),
        (
            "column_group_content",
            [0.0, 0.0, 200.0, 190.0],
            content(""),
            vec![
                ("k2", quarter),
                ("k3", shift(10.0, 10.0)),
                ("k1", shift(10.0, 130.0)),
            ],
        ),
        (
            "column_group",
            [0.0, 0.0, 200.0, 190.0],
            format!("{} {grid}", item("", "")),
            vec![("column_group_content", shift(0.0, 0.0))],
        ),
        ("stagger", [0.0, 0.0, 30.0, 20.0], String::new(), vec![]),
        (
            "stagger_wrapper",
            [0.0, 0.0, 200.0, 60.0],
            String::new(),
            [(120.0, 15.0), (0.0, 0.0), (40.0, 15.0), (80.0, 0.0)]
                .map(|(x, y)| ("stagger", shift(x, y)))
                .to_vec(),
        ),
        (
            "block_content",
            [0.0, 0.0, 300.0, 300.0],
            content("Block content"),
            vec![
                ("stagger_wrapper", shift(20.0, 20.0)),
                ("column_group", shift(20.0, 100.0)),
            ],
        ),
        (
            "block",
            [0.0, 0.0, 300.0, 300.0],
            item(&props(format!("/{n} (Block one)", n = k.name)), ""),
            vec![("block_content", shift(0.0, 0.0))],
        ),
        (
            "loose",
            [0.0, 0.0, 50.0, 50.0],
            content("Loose content"),
            vec![],
        ),
    ];
    // Page 2: broken data.
    let broken = format!(
        "{} {} {}",
        classic(format!(
            "/{c} (form) /{o} 7 /{p} << /{pn} 5 >> /{i} << /{g} << /{t} (f#10) /{m} [(f#1) (f#2) (f#3)] >> {props} >>",
            c = k.class,
            o = k.object_name,
            p = k.param,
            pn = k.param_name,
            i = k.item,
            g = k.graphic,
            t = k.trim_size,
            m = k.margins,
            props = props(format!(
                "/{n} 12 /{a} [1] /{d} 3 /{b} /Wide /{pg} (one) /{ts} 1.5",
                n = k.name,
                a = k.alias,
                d = k.die_shape,
                b = k.bleed,
                pg = k.page,
                ts = k.time_stamp,
            )),
        )),
        entry(k.grid, format!("/{c} [0 -1]", c = k.count)),
        entry(k.link, format!("/{a} 9", a = k.address)),
    );
    let long = props(format!("/{n} ({})", "N".repeat(1500), n = k.name));
    forms.push(("broken", [0.0, 0.0, 40.0, 40.0], broken, vec![]));
    forms.push(("bare_item", [0.0, 0.0, 40.0, 40.0], item("", ""), vec![]));
    forms.push(("long_name", [0.0, 0.0, 40.0, 40.0], item(&long, ""), vec![]));
    for level in 0..LAYOUT_CHAIN {
        let next = if level + 1 < LAYOUT_CHAIN {
            vec![("", shift(0.0, 0.0))]
        } else {
            vec![]
        };
        forms.push(("chain", [0.0, 0.0, 10.0, 10.0], String::new(), next));
    }
    // Page 3: no data.
    forms.push(("cell", [0.0, 0.0, 20.0, 20.0], String::new(), vec![]));
    forms.push((
        "wrapper",
        [0.0, 0.0, 100.0, 60.0],
        String::new(),
        [
            (80.0, 40.0),
            (0.0, 0.0),
            (40.0, 40.0),
            (80.0, 0.0),
            (0.0, 40.0),
            (40.0, 0.0),
        ]
        .map(|(x, y)| ("cell", shift(x, y)))
        .to_vec(),
    ));
    forms.push(("alone", [0.0, 0.0, 30.0, 30.0], String::new(), vec![]));
    let lattice = forms
        .iter()
        .find(|f| f.0 == "wrapper")
        .map_or_else(Vec::new, |f| f.3.clone());
    forms.push((
        "counted",
        [0.0, 0.0, 100.0, 60.0],
        entry(k.grid, format!("/{c} [2 2]", c = k.count)),
        lattice,
    ));
    let pages: [(&str, Places); 3] = [
        (
            "[0 0 1000 800]",
            vec![
                ("group_two", shift(500.0, 100.0)),
                ("loose", shift(700.0, 700.0)),
                ("mark", shift(20.0, 20.0)),
                ("block", shift(50.0, 450.0)),
                ("group_two", shift(500.0, 450.0)),
                ("mark", shift(900.0, 770.0)),
            ],
        ),
        (
            "[0 0 400 400]",
            vec![
                ("broken", shift(10.0, 10.0)),
                ("bare_item", shift(60.0, 10.0)),
                ("long_name", shift(110.0, 10.0)),
                ("chain", shift(200.0, 200.0)),
                ("counted", shift(10.0, 300.0)),
            ],
        ),
        (
            "[0 0 400 400]",
            vec![
                ("wrapper", shift(10.0, 10.0)),
                ("alone", shift(200.0, 200.0)),
            ],
        ),
    ];
    // Objects: 1 the catalog, 2 the page tree, 3 to 5 the pages, 6 to 8 their contents, then the
    // forms in order. A name stands for the first form of that name; the chain's "" for the next
    // form.
    let first_form = 9_usize;
    let object = |name: &str| {
        (forms.iter())
            .position(|f| f.0 == name)
            .map_or(0, |i| first_form + i)
    };
    let places = |list: &[(&str, [f64; 6])], own: usize| {
        let (mut content, mut resources) = (String::new(), String::new());
        for (i, (name, m)) in list.iter().enumerate() {
            let target = if name.is_empty() {
                own + 1
            } else {
                object(name)
            };
            content.push_str(&format!(
                "q {} {} {} {} {} {} cm /X{i} Do Q\n",
                m[0], m[1], m[2], m[3], m[4], m[5]
            ));
            resources.push_str(&format!("/X{i} {target} 0 R "));
        }
        (content, format!("<< /XObject << {resources}>> >>"))
    };
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
    ];
    let mut contents = Vec::new();
    for (n, (media, list)) in pages.iter().enumerate() {
        let (content, resources) = places(list, 0);
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox {media} /Resources {resources} /Contents {} 0 R >>",
                6 + n
            )
            .into_bytes(),
        );
        contents.push(stream("", content.as_bytes()));
    }
    objects.extend(contents);
    let mut ids = Vec::new();
    for (i, (name, [x0, y0, x1, y1], piece, list)) in forms.iter().enumerate() {
        let own = first_form + i;
        let (mut content, resources) = places(list, own);
        if list.is_empty() {
            content = format!("0 0 0 1 k {x0} {y0} {} {} re f", x1 - x0, y1 - y0);
        }
        let piece = if piece.is_empty() {
            String::new()
        } else {
            format!(" /PieceInfo << {piece} >>")
        };
        let dict = format!(
            "/Type /XObject /Subtype /Form /BBox [{x0} {y0} {x1} {y1}] /Resources {resources}{piece}"
        );
        objects.push(stream(&dict, content.as_bytes()));
        if !ids.iter().any(|(n, _)| n == name) {
            ids.push((*name, [u32::try_from(own).unwrap_or(0), 0]));
        }
    }
    LayoutSheet {
        bytes: assemble(&objects, ""),
        forms: ids,
    }
}





pub fn wire_pdf() -> Vec<u8> {
    let content = b"1 0 0 0 k 19.2 28.8 57.6 28.8 re f".to_vec();
    let media = "/MediaBox [0 0 96 96.24]";
    let page = |boxes: String| (boxes, "<< >>".to_owned(), content.clone());
    boxed_pages_pdf(&[page(media.to_owned()), page(format!("{media} /Rotate 90"))])
}

/// The dots of the letters a to z.
const BRAILLE_LETTERS: [&str; 26] = [
    "1", "12", "14", "145", "15", "124", "1245", "125", "24", "245", "13", "123", "134", "1345",
    "135", "1234", "12345", "1235", "234", "2345", "136", "1236", "2456", "1346", "13456", "1356",
];

/// The diameter of [`braille_pdf`]'s dots, mm: 9 pixels at 150 ppi.
pub const BRAILLE_DOT: f32 = 1.524;

/// [`braille_pdf`]'s page 1 in mm, x right and y up from its lower left corner: the lines of the
/// block shown and the place of their first dot, the same of the block in the layer that is off.
pub const BRAILLE_SHOWN: (&[&str], [f32; 2]) = (&["paracetamol", "tablets"], [15.0, 65.0]);
pub const BRAILLE_HIDDEN: (&[&str], [f32; 2]) = (&["film"], [15.0, 25.0]);
/// The unit of page 1's default user space in mm: its `/UserUnit` is 2.
pub const BRAILLE_UNIT: f32 = 2.0 * 25.4 / 72.0;

/// The middles of the dots of `lines` of letters a to z, at 2.5, 6.0 and 10.0 mm, the first dot
/// of the first cell at `first`; mm, x right and y up.
pub fn braille_dots(lines: &[&str], [x, y]: [f32; 2]) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        for (cell, letter) in text.bytes().enumerate() {
            let dots = BRAILLE_LETTERS
                .get(usize::from(letter.wrapping_sub(b'a')))
                .copied()
                .unwrap_or("");
            for dot in dots.bytes().map(|dot| f32::from(dot - b'1')) {
                let (column, row) = ((dot / 3.0).floor(), dot % 3.0);
                out.push([
                    x + 6.0 * cell as f32 + 2.5 * column,
                    y - 10.0 * line as f32 - 2.5 * row,
                ]);
            }
        }
    }
    out
}

/// A filled disc's path of four curves.
fn disc([x, y]: [f32; 2], r: f32) -> String {
    let k = 0.552_284_8 * r;
    format!(
        "{} {y} m {} {} {} {} {x} {} c {} {} {} {} {} {y} c {} {} {} {} {x} {} c {} {} {} {} {} {y} c h\n",
        x + r,
        x + r,
        y + k,
        x + k,
        y + r,
        y + r,
        x - k,
        y + r,
        x - r,
        y + k,
        x - r,
        x - r,
        y - k,
        x - k,
        y - r,
        y - r,
        x + k,
        y - r,
        x + r,
        y - k,
        x + r,
    )
}





pub fn braille_pdf() -> Vec<u8> {
    let r = BRAILLE_DOT / 2.0;
    let discs = |(lines, first): (&[&str], [f32; 2])| -> String {
        let mut out = String::from("/Dots cs 1 scn\n");
        for at in braille_dots(lines, first) {
            out.push_str(&disc(at, r));
        }
        out.push_str("f\n");
        out
    };
    let unit = 1.0 / BRAILLE_UNIT;
    let one = format!(
        "{unit} 0 0 {unit} 0 0 cm\n0.1 0.4 0.6 0 k 5 5 90 70 re f\n{}/OC /Hidden BDC\n{}EMC\n",
        discs(BRAILLE_SHOWN),
        discs(BRAILLE_HIDDEN)
    );
    let points = mm(1.0);
    let two = format!("{points} 0 0 {points} 0 0 cm\n{}", discs(BRAILLE_SHOWN));
    let dots = separation("Dots", [0.0, 0.0, 0.0, 0.5]);
    let side = |mm: f32| mm * unit;
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R] /D << /OFF [7 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /CropBox [{} {} {} {}] \
             /Rotate 90 /UserUnit 2 /Resources << /ColorSpace << /Dots {dots} >> \
             /Properties << /Hidden 7 0 R >> >> /Contents 4 0 R >>",
            side(100.0),
            side(80.0),
            side(4.0),
            side(3.0),
            side(96.0),
            side(77.0)
        )
        .into_bytes(),
        stream("", one.as_bytes()),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /ColorSpace \
             << /Dots {dots} >> >> /Contents 6 0 R >>",
            mm(100.0),
            mm(80.0)
        )
        .into_bytes(),
        stream("", two.as_bytes()),
        b"<< /Type /OCG /Name (Hidden braille) >>".to_vec(),
    ];
    assemble(&objects, "")
}

/// A file that is not a PDF, open by a reader of this process: its pages and inks as
/// given, each sample [`formula`] of its place on the page's raster, and the regions it was asked.
pub struct FormulaFile {
    pub pages: Vec<crate::FormatPage>,
    pub inks: Vec<crate::FormatInk>,
    pub at_once: usize,
    pub asked: std::sync::Mutex<Vec<[u32; 4]>>,
}

/// [`FormulaFile`]'s sample of the ink `ink` (its place in the file) at the pixel x, y of the page's
/// raster: another at each neighbor, ink, tile and block.
pub fn formula(ink: usize, x: u32, y: u32) -> u8 {
    ((ink as u32 * 31 + x * 7 + y * 13) % 251) as u8
}

impl crate::FormatFile for FormulaFile {
    fn format(&self) -> &str {
        "Formula"
    }

    fn pages(&self) -> &[crate::FormatPage] {
        &self.pages
    }

    fn inks(&self) -> &[crate::FormatInk] {
        &self.inks
    }

    fn at_once(&self) -> usize {
        self.at_once
    }

    fn draw(
        &self,
        page: usize,
        _ppi: u32,
        _tilt: crate::Tilt,
        region: [u32; 4],
        _cancel: &ifpdf_host::Cancel,
    ) -> Result<Vec<Vec<u8>>, crate::FormatError> {
        let asked = self.asked.lock();
        asked.unwrap_or_else(|held| held.into_inner()).push(region);
        let [left, top, right, bottom] = region;
        let inks = (self.pages.get(page - 1)).map_or(&[][..], |page| &page.inks);
        Ok((inks.iter())
            .map(|ink| {
                (top..bottom)
                    .flat_map(|y| (left..right).map(move |x| formula(*ink, x, y)))
                    .collect()
            })
            .collect())
    }
}
