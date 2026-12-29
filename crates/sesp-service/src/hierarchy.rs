//! Which records stand inside which: interior cells in their blocks, worlds with their
//! cells, and what each cell holds. It follows the groups of the file.
use sesp_format::{IndexedNode, NodeHeader};
use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
};

/// A part of the tree that is not a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    /// A block or sub-block of interior cells.
    Block(i32),
    SubBlock(i32),
    /// The same for the cells of a world, by their place on the map.
    ExteriorBlock(i16, i16),
    ExteriorSubBlock(i16, i16),
    /// What a cell always keeps loaded, loads with itself, and shows from far away.
    Persistent,
    Temporary,
    VisibleDistant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeItem {
    Folder(Folder),
    /// A record by its type and its row in that type.
    Record {
        kind: usize,
        row: usize,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct TreeNode {
    pub item: TreeItem,
    /// The same for the same place after the file is read again.
    pub key: u64,
    pub children: Vec<usize>,
}

/// The records that stand inside cells and worlds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Hierarchy {
    nodes: Vec<TreeNode>,
    cells: Vec<usize>,
    worlds: Vec<usize>,
    interiors: usize,
    /// For the types that have records in the tree, the rows that are not in it.
    loose: HashMap<usize, Vec<usize>>,
}

impl Hierarchy {
    pub fn node(&self, at: usize) -> Option<&TreeNode> {
        self.nodes.get(at)
    }

    /// Where the tree of a record type starts: the blocks of interior cells for
    /// cells, the worlds for worlds, and nothing for every other type.
    pub fn roots(&self, signature: [u8; 4]) -> &[usize] {
        match &signature {
            b"CELL" => &self.cells,
            b"WRLD" => &self.worlds,
            _ => &[],
        }
    }

    /// The rows of a type that are listed under the type itself. `None` means all.
    pub fn loose(&self, kind: usize) -> Option<&[usize]> {
        self.loose.get(&kind).map(Vec::as_slice)
    }

    /// How many records stand directly in the list of a type.
    pub fn listed(&self, kind: usize, signature: [u8; 4], total: usize) -> usize {
        let loose = self.loose(kind).map_or(total, <[usize]>::len);
        loose
            + match &signature {
                b"CELL" => self.interiors,
                b"WRLD" => self.worlds.len(),
                _ => 0,
            }
    }
}

/// An open group of the file: how deep it is and where its records go.
struct Open {
    depth: usize,
    into: Option<Into>,
}

/// The roots of the cells or the worlds, or the children of a node.
#[derive(Clone, Copy)]
enum Into {
    Cells,
    Worlds,
    Node(usize),
}

#[derive(Default)]
struct Builder {
    tree: Hierarchy,
}

impl Builder {
    fn list(&mut self, into: Into) -> &mut Vec<usize> {
        match into {
            Into::Cells => &mut self.tree.cells,
            Into::Worlds => &mut self.tree.worlds,
            Into::Node(at) => &mut self.tree.nodes[at].children,
        }
    }

    fn add(&mut self, into: Into, item: TreeItem, identity: impl Hash) -> usize {
        let mut hasher = DefaultHasher::new();
        match into {
            Into::Cells => 0u64.hash(&mut hasher),
            Into::Worlds => 1u64.hash(&mut hasher),
            Into::Node(at) => self.tree.nodes[at].key.hash(&mut hasher),
        }
        identity.hash(&mut hasher);
        let at = self.tree.nodes.len();
        self.tree.nodes.push(TreeNode {
            item,
            key: hasher.finish(),
            children: Vec::new(),
        });
        self.list(into).push(at);
        at
    }
}

/// Arrange the records of the cell and world groups, given the nodes in file order.
/// `kinds` are the record types in the order that the index lists them: by signature.
pub(crate) fn build(index: &[IndexedNode], kinds: &[[u8; 4]]) -> Hierarchy {
    let mut builder = Builder::default();
    let mut open: Vec<Open> = Vec::new();
    // Rows are counted as the index counts them: by type, in file order.
    let mut rows: BTreeMap<[u8; 4], usize> = BTreeMap::new();
    let mut taken: BTreeMap<[u8; 4], Vec<usize>> = BTreeMap::new();
    // The records that can have children, by their FormID.
    let mut parents: HashMap<u32, usize> = HashMap::new();
    let mut ids: Vec<u32> = Vec::new();
    for node in index {
        while open.last().is_some_and(|group| group.depth >= node.depth) {
            open.pop();
        }
        let into = open.last().and_then(|group| group.into);
        match node.header {
            NodeHeader::Group {
                label, group_type, ..
            } => {
                let number = i32::from_le_bytes(label);
                // The label of a block on a map is its row, then its column.
                let place = (
                    i16::from_le_bytes([label[2], label[3]]),
                    i16::from_le_bytes([label[0], label[1]]),
                );
                let folder = match group_type {
                    2 => Some(Folder::Block(number)),
                    3 => Some(Folder::SubBlock(number)),
                    4 => Some(Folder::ExteriorBlock(place.0, place.1)),
                    5 => Some(Folder::ExteriorSubBlock(place.0, place.1)),
                    8 => Some(Folder::Persistent),
                    9 => Some(Folder::Temporary),
                    10 => Some(Folder::VisibleDistant),
                    _ => None,
                };
                let below = match group_type {
                    0 if label == *b"CELL" => Some(Into::Cells),
                    0 if label == *b"WRLD" => Some(Into::Worlds),
                    // The children of a world or a cell stand under its record.
                    1 | 6 => match (into, parents.get(&u32::from_le_bytes(label))) {
                        (Some(_), Some(parent)) => Some(Into::Node(*parent)),
                        _ => into,
                    },
                    _ => match (into, folder) {
                        (Some(into), Some(folder)) => Some(Into::Node(builder.add(
                            into,
                            TreeItem::Folder(folder),
                            folder,
                        ))),
                        _ => None,
                    },
                };
                open.push(Open {
                    depth: node.depth,
                    into: below,
                });
            }
            NodeHeader::Record {
                signature, form_id, ..
            } => {
                let row = rows.entry(signature).or_default();
                if let Some(into) = into {
                    let kind = kinds.binary_search(&signature).unwrap_or(0);
                    let item = TreeItem::Record { kind, row: *row };
                    let at = builder.add(into, item, form_id);
                    ids.resize(at + 1, 0);
                    ids[at] = form_id;
                    taken.entry(signature).or_default().push(*row);
                    if signature == *b"CELL" || signature == *b"WRLD" {
                        parents.insert(form_id, at);
                    }
                }
                *row += 1;
            }
        }
    }
    let Builder { mut tree } = builder;
    for (signature, taken) in taken {
        let Some(kind) = kinds.iter().position(|kind| *kind == signature) else {
            continue;
        };
        let mut taken = taken.into_iter().peekable();
        let loose = (0..rows[&signature]).filter(|row| taken.next_if_eq(row).is_none());
        tree.loose.insert(kind, loose.collect());
    }
    // Interior cells are the cells under the blocks, at whatever depth.
    let mut below = tree.cells.clone();
    while let Some(at) = below.pop() {
        match tree.nodes[at].item {
            TreeItem::Folder(_) => below.extend(&tree.nodes[at].children),
            TreeItem::Record { .. } => tree.interiors += 1,
        }
    }
    // As SSEEdit lists them: records by FormID, then folders by their number.
    ids.resize(tree.nodes.len(), 0);
    let order = |nodes: &[TreeNode], at: usize| match nodes[at].item {
        TreeItem::Record { .. } => (0, ids[at], (0, 0, 0)),
        TreeItem::Folder(folder) => (1, 0, rank(folder)),
    };
    for at in 0..tree.nodes.len() {
        let mut children = std::mem::take(&mut tree.nodes[at].children);
        children.sort_by_key(|child| order(&tree.nodes, *child));
        children.shrink_to_fit();
        tree.nodes[at].children = children;
    }
    let mut cells = std::mem::take(&mut tree.cells);
    cells.sort_by_key(|at| order(&tree.nodes, *at));
    let mut worlds = std::mem::take(&mut tree.worlds);
    worlds.sort_by_key(|at| order(&tree.nodes, *at));
    (tree.cells, tree.worlds) = (cells, worlds);
    tree.nodes.shrink_to_fit();
    tree
}

fn rank(folder: Folder) -> (u8, i32, i32) {
    match folder {
        Folder::Persistent => (0, 0, 0),
        Folder::Temporary => (1, 0, 0),
        Folder::VisibleDistant => (2, 0, 0),
        Folder::Block(number) | Folder::SubBlock(number) => (3, number, 0),
        Folder::ExteriorBlock(x, y) | Folder::ExteriorSubBlock(x, y) => {
            (4, i32::from(x), i32::from(y))
        }
    }
}
