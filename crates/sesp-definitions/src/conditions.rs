// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A condition (`CTDA`), read as SSEEdit reads it. For showing only.

use crate::{Names, condition_table::FUNCTIONS};

/// What a function takes, as its definition says.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Parameter {
    None,
    Float,
    Number,
    /// The text is in the `CIS1` or `CIS2` subrecord that follows.
    Text,
    Names(Names),
    Link,
    /// A link that the condition's flags can turn into a number.
    Reference,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// The function takes nothing here.
    None,
    Link(u32),
    Float(f32),
    Number(i32),
    Name(&'static str),
    /// Not known what these bytes are.
    Bytes([u8; 4]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub function: u16,
    pub name: Option<&'static str>,
    pub operator: &'static str,
    /// The next condition is joined with OR instead of AND.
    pub or: bool,
    pub swap_subject_and_target: bool,
    /// A `Float`, or a `Link` to a global.
    pub comparison: Value,
    pub parameters: [Value; 2],
    pub run_on: u32,
    /// Set when the condition runs on one reference.
    pub reference: Option<u32>,
}

const RUN_ON: [&str; 8] = [
    "Subject",
    "Target",
    "Reference",
    "Combat Target",
    "Linked Reference",
    "Quest Alias",
    "Package Data",
    "Event Data",
];

impl Condition {
    /// `None` for who the condition is about when the number is not one SSEEdit names.
    pub fn run_on_name(&self) -> Option<&'static str> {
        RUN_ON.get(self.run_on as usize).copied()
    }
}

fn word(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
    bytes.get(at..at + 4)?.try_into().ok()
}

/// `None` when the bytes are too short to be a condition.
pub fn condition(bytes: &[u8]) -> Option<Condition> {
    let flags = *bytes.first()?;
    let comparison = word(bytes, 4)?;
    let function = u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?);
    let found = FUNCTIONS
        .binary_search_by_key(&function, |entry| entry.0)
        .ok()
        .map(|at| &FUNCTIONS[at]);
    let parameter = |at: usize, kind: Option<Parameter>| {
        let raw = word(bytes, at)?;
        let number = u32::from_le_bytes(raw);
        Some(match kind {
            None => Value::Bytes(raw),
            Some(Parameter::None) => Value::None,
            Some(Parameter::Float) => Value::Float(f32::from_bits(number)),
            Some(Parameter::Number) => Value::Number(number as i32),
            Some(Parameter::Text) => Value::Bytes(raw),
            Some(Parameter::Names(names)) => names
                .iter()
                .find(|(value, _)| *value == number)
                .map_or(Value::Number(number as i32), |(_, name)| Value::Name(name)),
            Some(Parameter::Link) => Value::Link(number),
            // "Use aliases" and "use packdata" replace the link with a number.
            Some(Parameter::Reference) if flags & 0x0A != 0 => Value::Number(number as i32),
            Some(Parameter::Reference) => Value::Link(number),
        })
    };
    let run_on = word(bytes, 20).map_or(0, u32::from_le_bytes);
    let reference = if run_on == 2 {
        word(bytes, 24).map(u32::from_le_bytes)
    } else {
        None
    };
    Some(Condition {
        function,
        name: found.map(|entry| entry.1),
        operator: match flags >> 5 {
            0 => "=",
            1 => "!=",
            2 => ">",
            3 => ">=",
            4 => "<",
            5 => "<=",
            _ => "?",
        },
        or: flags & 0x01 != 0,
        swap_subject_and_target: flags & 0x10 != 0,
        comparison: if flags & 0x04 != 0 {
            Value::Link(u32::from_le_bytes(comparison))
        } else {
            Value::Float(f32::from_le_bytes(comparison))
        },
        parameters: [
            parameter(12, found.map(|entry| entry.2))?,
            parameter(16, found.map(|entry| entry.3))?,
        ],
        run_on,
        reference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(flags: u8, comparison: u32, function: u16, values: [u32; 4]) -> Vec<u8> {
        let mut out = vec![flags, 0, 0, 0];
        out.extend(comparison.to_le_bytes());
        out.extend(function.to_le_bytes());
        out.extend([0, 0]);
        out.extend(values.into_iter().flat_map(u32::to_le_bytes));
        out.extend((-1i32).to_le_bytes());
        out
    }

    #[test]
    fn functions_are_in_number_order() {
        assert!(FUNCTIONS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[test]
    fn a_function_says_what_its_parameters_are() {
        let one = 1f32.to_bits();
        let race = condition(&bytes(0, one, 69, [0x13746, 0, 0, 0])).unwrap();
        assert_eq!(race.name, Some("GetIsRace"));
        assert_eq!((race.operator, race.or), ("=", false));
        assert_eq!(race.comparison, Value::Float(1.0));
        assert_eq!(race.parameters, [Value::Link(0x13746), Value::None]);
        assert_eq!(
            (race.run_on_name(), race.reference),
            (Some("Subject"), None)
        );
        let sex = condition(&bytes(0x21, one, 70, [1, 0, 1, 0])).unwrap();
        assert_eq!((sex.operator, sex.or), ("!=", true));
        assert_eq!(sex.parameters[0], Value::Name("Female"));
        assert_eq!(sex.run_on_name(), Some("Target"));
        // Compared with a global, on one reference.
        let global = condition(&bytes(0x64, 0x39, 14, [24, 0, 2, 0x14])).unwrap();
        assert_eq!(global.operator, ">=");
        assert_eq!(global.comparison, Value::Link(0x39));
        assert_eq!(global.reference, Some(0x14));
        assert!(matches!(global.parameters[0], Value::Name(_)));
    }

    #[test]
    fn flags_turn_references_into_numbers_and_unknown_things_stay_bytes() {
        let alias = condition(&bytes(0x92, 0, 1, [3, 0, 9, 0])).unwrap();
        assert_eq!(alias.parameters[0], Value::Number(3));
        assert!(alias.swap_subject_and_target);
        assert_eq!((alias.operator, alias.run_on_name()), ("<", None));
        let unknown = condition(&bytes(0xC0, 0, 0xFFFF, [7, 8, 0, 0])).unwrap();
        assert_eq!((unknown.name, unknown.operator), (None, "?"));
        assert_eq!(unknown.parameters[1], Value::Bytes(8u32.to_le_bytes()));
        for short in 0..20 {
            assert_eq!(condition(&vec![0; short]), None);
        }
        assert!(condition(&[0; 20]).is_some());
    }
}
