//! What to call records that usually have no name: cells by their place on the map,
//! placed objects and actors by what they place and where.
use super::{
    InspectionSummary, Plugin, RecordLabel, RecordName, RelativeReference, open_plugin,
    query::{LinkLabel, Reader},
    read_labels, read_plugin, resolve_relative_reference, search_plugin_form_id,
};
use crate::labels::signature_label;
use std::{
    collections::HashMap,
    io::{self, BufReader},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Record types that put a copy of another record into a cell.
const PLACED: [[u8; 4]; 10] = [
    *b"REFR", *b"ACHR", *b"PGRE", *b"PMIS", *b"PHZD", *b"PARW", *b"PBAR", *b"PBEA", *b"PCON",
    *b"PFLA",
];

/// Where a record is, or what it places and where.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The position of an outdoor cell in its world.
    pub grid: Option<(i32, i32)>,
    /// What a placed record places, told as SSEEdit does: `EditorID "Name" [TYPE:FormID]`,
    /// or the master's name and object ID when the master cannot be read.
    pub base: Option<String>,
    /// The cell that holds a placed record: its EditorID, position or FormID.
    pub cell: Option<String>,
    base_id: Option<u32>,
}

/// What one record says about its own place.
pub(crate) fn own_place(signature: [u8; 4], details: &sesp_format::RecordDetails) -> Option<Place> {
    let field = |wanted: &[u8; 4]| {
        let mut items = details.subrecords.iter();
        let at = items.position(|item| item.signature == *wanted)?;
        details.subrecord_bytes(at)
    };
    let number = |bytes: &[u8], at: usize| {
        let four = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(four))
    };
    let place = if signature == *b"CELL" {
        // The first bit of DATA marks an interior, which has no place on a map.
        if field(b"DATA").is_some_and(|data| data.first().is_some_and(|flags| flags & 1 != 0)) {
            return None;
        }
        let bytes = field(b"XCLC")?;
        Place {
            grid: Some((number(bytes, 0)? as i32, number(bytes, 4)? as i32)),
            ..Place::default()
        }
    } else if PLACED.contains(&signature) {
        Place {
            base_id: Some(number(field(b"NAME")?, 0)?),
            ..Place::default()
        }
    } else {
        return None;
    };
    Some(place)
}

/// Like [`crate::record_labels`] for one group of an index, and also says what placed
/// records place and in which cell. Bases from masters are read through `reader`,
/// which keeps their indexes for the next time.
pub fn group_labels(
    root: &Path,
    name: &str,
    index: &InspectionSummary,
    type_index: usize,
    reader: &Reader,
    cancelled: &AtomicBool,
) -> io::Result<Vec<RecordLabel>> {
    let kind = index.types.get(type_index).ok_or_else(missing)?;
    let of = (kind.signature, kind.records.as_slice());
    labels_at(root, name, index, of, reader, cancelled)
}

/// The same for some rows of a group, such as the placed records of one cell.
pub fn row_labels(
    root: &Path,
    name: &str,
    index: &InspectionSummary,
    type_index: usize,
    rows: &[usize],
    reader: &Reader,
    cancelled: &AtomicBool,
) -> io::Result<Vec<RecordLabel>> {
    let kind = index.types.get(type_index).ok_or_else(missing)?;
    let records: Option<Vec<_>> = rows
        .iter()
        .map(|row| kind.records.get(*row).cloned())
        .collect();
    let records = records.ok_or_else(missing)?;
    let of = (kind.signature, records.as_slice());
    labels_at(root, name, index, of, reader, cancelled)
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "no such record group")
}

fn labels_at(
    root: &Path,
    name: &str,
    index: &InspectionSummary,
    (signature, records): ([u8; 4], &[crate::RecordLocation]),
    reader: &Reader,
    cancelled: &AtomicBool,
) -> io::Result<Vec<RecordLabel>> {
    let mut labels = crate::record_labels(root, name, signature, records, cancelled)?;
    if !PLACED.contains(&signature) {
        return Ok(labels);
    }
    let mut file = BufReader::new(open_plugin(root, name)?);
    let (_, plugin) = read_plugin(name.to_owned(), &mut file)?;
    // Ask for all bases from masters at once.
    let elsewhere: Vec<u32> = labels
        .iter()
        .filter_map(|label| label.place.as_ref()?.base_id)
        .filter(|raw| search_plugin_form_id(index, *raw).matches.is_empty())
        .collect();
    let masters: HashMap<u32, LinkLabel> = reader
        .link_labels(root, &plugin, &elsewhere, cancelled)?
        .into_iter()
        .collect();
    let mut names = Names {
        root,
        file,
        plugin,
        index,
        masters,
        cells: HashMap::new(),
        bases: HashMap::new(),
    };
    for (label, location) in labels.iter_mut().zip(records) {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "label read cancelled",
            ));
        }
        let place = label.place.get_or_insert_default();
        place.base = place.base_id.map(|raw| names.base(raw, cancelled));
        place.cell = index
            .cell_of(location.offset)
            .map(|raw| names.cell(raw, cancelled));
    }
    Ok(labels)
}

/// A base record as SSEEdit writes it.
fn told(signature: [u8; 4], editor_id: Option<&str>, name: Option<&str>, raw: u32) -> String {
    let mut text = String::new();
    if let Some(id) = editor_id {
        text.push_str(id);
        text.push(' ');
    }
    if let Some(name) = name {
        text.push_str(&format!("\"{name}\" "));
    }
    format!("{text}[{}:{raw:08X}]", signature_label(signature))
}

/// Names of the records that placed records point to, each read once.
struct Names<'a> {
    root: &'a Path,
    file: BufReader<crate::session::PluginFile>,
    plugin: Plugin,
    index: &'a InspectionSummary,
    masters: HashMap<u32, LinkLabel>,
    cells: HashMap<u32, String>,
    bases: HashMap<u32, String>,
}

impl Names<'_> {
    /// A record of this plugin, with its type.
    fn own(&mut self, raw: u32, cancelled: &AtomicBool) -> Option<([u8; 4], RecordLabel)> {
        let found = search_plugin_form_id(self.index, raw);
        let found = found.matches.first()?;
        let kind = &self.index.types[found.type_index];
        let one = &kind.records[found.record_index..=found.record_index];
        let localized = self.plugin.localized;
        let read = read_labels(&mut self.file, localized, kind.signature, one, cancelled);
        let label = read.ok().and_then(|mut read| read.pop());
        Some((kind.signature, label.unwrap_or_default()))
    }

    fn base(&mut self, raw: u32, cancelled: &AtomicBool) -> String {
        if let Some(name) = self.bases.get(&raw) {
            return name.clone();
        }
        let name = if let Some(link) = self.masters.get(&raw) {
            let editor_id = link.editor_id.as_deref();
            told(link.signature, editor_id, link.name.as_deref(), raw)
        } else if let Some((signature, mut label)) = self.own(raw, cancelled) {
            crate::name_labels(
                self.root,
                &self.plugin.name,
                std::slice::from_mut(&mut label),
            );
            let name = match &label.name {
                RecordName::Text(name) => Some(name.as_str()),
                _ => None,
            };
            told(signature, label.editor_id.as_deref(), name, raw)
        } else {
            match resolve_relative_reference(&self.plugin, raw) {
                RelativeReference::Slot { plugin, object_id } => {
                    format!("{plugin} {object_id:06X}")
                }
                _ => format!("{raw:08X}"),
            }
        };
        self.bases.insert(raw, name.clone());
        name
    }

    /// A cell is told by its EditorID, its place on the map or its FormID.
    fn cell(&mut self, raw: u32, cancelled: &AtomicBool) -> String {
        if let Some(name) = self.cells.get(&raw) {
            return name.clone();
        }
        let label = self.own(raw, cancelled).map(|(_, label)| label);
        let name = label.and_then(|label| {
            let grid = label.place.and_then(|place| place.grid);
            label
                .editor_id
                .or_else(|| grid.map(|(x, y)| format!("<{x}, {y}>")))
        });
        let name = name.unwrap_or_else(|| format!("{raw:08X}"));
        self.cells.insert(raw, name.clone());
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect_plugin;

    fn sub(signature: &[u8; 4], value: &[u8]) -> Vec<u8> {
        let length = (value.len() as u16).to_le_bytes();
        [signature.as_slice(), &length, value].concat()
    }

    fn record(signature: &[u8; 4], id: u32, fields: &[Vec<u8>]) -> Vec<u8> {
        let body = fields.concat();
        let mut out = [0; 24];
        out[..4].copy_from_slice(signature);
        out[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
        out[12..16].copy_from_slice(&id.to_le_bytes());
        [out.as_slice(), &body].concat()
    }

    fn group(label: [u8; 4], kind: i32, content: &[Vec<u8>]) -> Vec<u8> {
        let body = content.concat();
        let size = (body.len() as u32 + 24).to_le_bytes();
        let kind = kind.to_le_bytes();
        [b"GRUP".as_slice(), &size, &label, &kind, &[0; 8], &body].concat()
    }

    fn cell(id: u32, name: &str, interior: bool, at: (i32, i32)) -> Vec<u8> {
        let mut fields = Vec::new();
        if !name.is_empty() {
            fields.push(sub(b"EDID", format!("{name}\0").as_bytes()));
        }
        fields.push(sub(b"DATA", &[u8::from(interior), 0]));
        let at = [at.0.to_le_bytes(), at.1.to_le_bytes(), [0; 4]].concat();
        fields.push(sub(b"XCLC", &at));
        record(b"CELL", id, &fields)
    }

    fn placed(signature: &[u8; 4], id: u32, base: u32) -> Vec<u8> {
        record(signature, id, &[sub(b"NAME", &base.to_le_bytes())])
    }

    /// The content of a cell: group 6 with the temporary records in group 9.
    fn inside(cell: u32, content: &[Vec<u8>]) -> Vec<u8> {
        let label = cell.to_le_bytes();
        group(label, 6, &[group(label, 9, content)])
    }

    fn world() -> Vec<u8> {
        let header = record(b"TES4", 0, &[sub(b"MAST", b"Base.esm\0")]);
        let statics = group(
            *b"STAT",
            0,
            &[
                record(b"STAT", 0x0100_0001, &[sub(b"EDID", b"Wall\0")]),
                record(b"STAT", 0x0100_0002, &[]),
            ],
        );
        let cells = group(
            *b"CELL",
            0,
            &[
                cell(0x0100_0010, "", false, (19, -28)),
                inside(
                    0x0100_0010,
                    &[
                        placed(b"REFR", 0x0100_0020, 0x0100_0001),
                        placed(b"REFR", 0x0100_0021, 0x0100_0002),
                        placed(b"ACHR", 0x0100_0022, 0x0000_0ABC),
                        record(b"REFR", 0x0100_0023, &[]),
                    ],
                ),
                cell(0x0100_0011, "Home", true, (0, 0)),
                inside(0x0100_0011, &[placed(b"REFR", 0x0100_0024, 0x0100_0001)]),
                cell(0x0100_0012, "", true, (0, 0)),
                inside(0x0100_0012, &[placed(b"REFR", 0x0100_0025, 0x0100_0011)]),
            ],
        );
        // One placed record that is in no cell.
        let loose = group(*b"REFR", 0, &[placed(b"REFR", 0x0100_0026, 0x0100_0010)]);
        [header, statics, cells, loose].concat()
    }

    #[test]
    fn cells_and_placed_records_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("World.esp"), world()).unwrap();
        let go = AtomicBool::new(false);
        let index = inspect_plugin(dir.path(), "World.esp", &go).unwrap();
        let reader = Reader::default();
        let of = |signature: &[u8; 4]| {
            let kind = index
                .types
                .iter()
                .position(|kind| kind.signature == *signature)
                .unwrap();
            group_labels(dir.path(), "World.esp", &index, kind, &reader, &go).unwrap()
        };
        let grids: Vec<_> = of(b"CELL")
            .iter()
            .map(|label| label.place.as_ref().and_then(|place| place.grid))
            .collect();
        assert_eq!(grids, [Some((19, -28)), None, None]);
        let told = |labels: &[RecordLabel]| -> Vec<(Option<String>, Option<String>)> {
            let places = labels.iter().map(|label| label.place.clone().unwrap());
            places.map(|place| (place.base, place.cell)).collect()
        };
        let pair = |base: &str, cell: &str| {
            let text = |it: &str| (!it.is_empty()).then(|| it.to_owned());
            (text(base), text(cell))
        };
        assert_eq!(
            told(&of(b"REFR")),
            [
                pair("Wall [STAT:01000001]", "<19, -28>"),
                pair("[STAT:01000002]", "<19, -28>"),
                pair("", "<19, -28>"),
                pair("Wall [STAT:01000001]", "Home"),
                // A cell without an EditorID or a position keeps its FormID.
                pair("Home [CELL:01000011]", "01000012"),
                pair("[CELL:01000010]", ""),
            ]
        );
        // A master that is not there is named with the object ID.
        assert_eq!(told(&of(b"ACHR")), [pair("Base.esm 000ABC", "<19, -28>")]);
        // Once it is, its record is told as SSEEdit tells it.
        let water = [sub(b"EDID", b"Water\0"), sub(b"FULL", b"Still water\0")];
        let group = group(*b"ACTI", 0, &[record(b"ACTI", 0xABC, &water)]);
        let master = [record(b"TES4", 0, &[]), group].concat();
        std::fs::write(dir.path().join("Base.esm"), master).unwrap();
        assert_eq!(
            told(&of(b"ACHR")),
            [pair("Water \"Still water\" [ACTI:00000ABC]", "<19, -28>")]
        );
        assert!(of(b"STAT").iter().all(|label| label.place.is_none()));

        let failed = |kind, cancel: bool| {
            let cancel = AtomicBool::new(cancel);
            group_labels(dir.path(), "World.esp", &index, kind, &reader, &cancel)
                .unwrap_err()
                .kind()
        };
        assert_eq!(failed(99, false), io::ErrorKind::InvalidInput);
        assert_eq!(failed(0, true), io::ErrorKind::Interrupted);
    }
}
