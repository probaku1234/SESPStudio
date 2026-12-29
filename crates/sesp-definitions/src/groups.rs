// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sorting a record's flat subrecord list into its groups.

use crate::{Group, Member, Signature};

/// A subrecord by its position in the record, or a group of them.
#[derive(Debug, PartialEq, Eq)]
pub enum Node {
    One(usize),
    Group {
        name: &'static str,
        /// One entry of a list.
        repeats: bool,
        children: Vec<Node>,
    },
}

/// Arrange subrecords, given in file order, into the groups of their record type. Every
/// position appears exactly once and in order; what no group claims stays on its own.
///
/// Members are followed in the order of the definition, so one subrecord listed at
/// several places is told apart by where it stands.
pub fn arrange(members: &'static [Member], signatures: &[Signature]) -> Vec<Node> {
    let mut next = 0;
    let mut at = 0;
    let mut nodes = Vec::new();
    while next < signatures.len() {
        // A record written in another order still gets its groups.
        let signature = signatures[next];
        let found = place(members, at, signature).or_else(|| place_before(members, at, signature));
        match found {
            Some(found) => at = found.take(signatures, &mut next, &mut nodes),
            None => {
                nodes.push(Node::One(next));
                next += 1;
            }
        }
    }
    nodes
}

/// Where a subrecord goes among the members of one group.
struct Place {
    index: usize,
    /// The group to open, or none for a subrecord on its own.
    group: Option<&'static Group>,
}

impl Place {
    /// Takes what goes here and returns the first member that can follow it.
    fn take(self, signatures: &[Signature], next: &mut usize, nodes: &mut Vec<Node>) -> usize {
        match self.group {
            Some(group) => {
                nodes.push(take(group, signatures, next));
                // A group that repeats can start again at the same place.
                self.index + usize::from(!group.repeats)
            }
            None => {
                nodes.push(Node::One(*next));
                *next += 1;
                self.index + 1
            }
        }
    }
}

/// Whether a member can start with this subrecord. A group starts with its first member.
fn starts(member: &'static Member, signature: Signature) -> Option<Option<&'static Group>> {
    match member {
        Member::One(one) => (one.signature == signature).then_some(None),
        Member::Group(group) => {
            let first = group.members.first()?;
            starts(first, signature).map(|_| Some(group))
        }
        Member::Choice(alternatives) => alternatives
            .iter()
            .find_map(|alternative| starts(alternative, signature)),
    }
}

fn place(members: &'static [Member], from: usize, signature: Signature) -> Option<Place> {
    let after = members.iter().enumerate().skip(from);
    let mut found = after.filter_map(|(index, member)| {
        starts(member, signature).map(|group| Place { index, group })
    });
    found.next()
}

/// The closest earlier member, so that one stray subrecord does not send the rest of a
/// list into an unrelated group that happens to start the same way.
fn place_before(members: &'static [Member], to: usize, signature: Signature) -> Option<Place> {
    let before = members.iter().enumerate().take(to).rev();
    let mut found = before.filter_map(|(index, member)| {
        starts(member, signature).map(|group| Place { index, group })
    });
    found.next()
}

/// One instance of a group. It ends at a subrecord that no later member takes.
fn take(group: &'static Group, signatures: &[Signature], next: &mut usize) -> Node {
    let mut at = 0;
    let mut children = Vec::new();
    while *next < signatures.len() {
        let Some(found) = place(group.members, at, signatures[*next]) else {
            break;
        };
        at = found.take(signatures, next, &mut children);
    }
    Node::Group {
        name: group.name,
        repeats: group.repeats,
        children,
    }
}
