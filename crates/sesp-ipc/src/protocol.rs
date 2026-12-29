//! What the helper can ask and what the app answers, one of each per connection.
use serde::{Deserialize, Serialize};
use std::io;

/// Both programs come from the same build, so other versions are refused.
const VERSION: u32 = 4;

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    message: T,
}

/// Everything only reads, except that suggestions are kept for the user to review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    ListPlugins,
    PluginContents {
        plugin: String,
    },
    SearchRecords {
        text: String,
        plugin: Option<String>,
        record_type: Option<String>,
        limit: usize,
        offset: usize,
    },
    ReadRecord {
        plugin: String,
        form_id: String,
    },
    FindReferences {
        plugin: String,
        form_id: String,
    },
    SuggestChanges {
        reason: String,
        changes: Vec<SuggestedChange>,
    },
    SuggestCopy {
        reason: String,
        copy: SuggestedCopy,
    },
    ListSuggestions,
}

/// The new value is `value` or `record`, as the field needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestedChange {
    pub plugin: String,
    pub form_id: String,
    pub field: String,
    pub number: Option<usize>,
    pub entry: Option<usize>,
    pub part: Option<String>,
    pub action: Action,
    pub value: Option<String>,
    pub record: Option<LinkedRecord>,
}

/// Records of one plugin to copy together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestedCopy {
    pub from: String,
    /// FormIDs with their new EditorIDs, which overrides do not have.
    pub records: Vec<(String, Option<String>)>,
    pub into: String,
    pub new_plugin: bool,
    /// Only for a new plugin.
    pub light: bool,
    pub overrides: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Set,
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedRecord {
    pub plugin: String,
    pub form_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Plugins(PluginList),
    /// What the other questions found, passed on as it is.
    Data(serde_json::Value),
    Error(String),
}

/// The plugins in the app's record list, in its order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginList {
    pub plugins: Vec<OpenPlugin>,
    /// The plugin whose record or header is shown on the right.
    pub shown: Option<String>,
    /// The record that is open there, unless it is the file header.
    pub shown_record: Option<ShownRecord>,
    /// Plugins in the Data directory that are not loaded in the app.
    pub not_loaded: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownRecord {
    pub form_id: String,
    pub r#type: String,
    pub editor_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPlugin {
    pub name: String,
    /// False when it is only loaded because another plugin needs it.
    pub selected: bool,
    pub masters: Vec<String>,
    /// It has no file yet.
    pub is_new: bool,
    pub unsaved_changes: usize,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) fn encode(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let version = VERSION;
    serde_json::to_vec(&Envelope { version, message }).map_err(io::Error::other)
}

pub(crate) fn decode<T: for<'a> Deserialize<'a>>(bytes: &[u8]) -> io::Result<T> {
    // The version is read first, since another one can have other messages.
    let envelope: Envelope<serde_json::Value> =
        serde_json::from_slice(bytes).map_err(|error| invalid(error.to_string()))?;
    if envelope.version != VERSION {
        return Err(invalid(
            "SESPstudio and sespstudio-mcp are from different versions; build both again",
        ));
    }
    serde_json::from_value(envelope.message).map_err(|error| invalid(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_and_other_versions_are_refused() {
        let list = PluginList {
            plugins: vec![OpenPlugin {
                name: "의상 [A].esp".into(),
                selected: true,
                masters: vec!["Skyrim.esm".into()],
                is_new: false,
                unsaved_changes: 2,
            }],
            shown: Some("의상 [A].esp".into()),
            shown_record: Some(ShownRecord {
                form_id: "01000800".into(),
                r#type: "ARMO".into(),
                editor_id: None,
            }),
            not_loaded: 7,
        };
        let data = Reply::Data(serde_json::json!({"records": [1.5, null]}));
        for reply in [Reply::Plugins(list), data, Reply::Error("no".into())] {
            assert_eq!(decode::<Reply>(&encode(&reply).unwrap()).unwrap(), reply);
        }
        let request = encode(&Request::ListPlugins).unwrap();
        assert_eq!(decode::<Request>(&request).unwrap(), Request::ListPlugins);
        let suggestion = Request::SuggestChanges {
            reason: "lighter".into(),
            changes: vec![SuggestedChange {
                plugin: "의상 [A].esp".into(),
                form_id: "01000800".into(),
                field: "KWDA".into(),
                number: None,
                entry: Some(2),
                part: None,
                action: Action::Remove,
                value: None,
                record: Some(LinkedRecord {
                    plugin: "Skyrim.esm".into(),
                    form_id: "0006BBD3".into(),
                }),
            }],
        };
        let sent = encode(&suggestion).unwrap();
        assert_eq!(decode::<Request>(&sent).unwrap(), suggestion);
        let newer = br#"{"version":5,"message":{"something":"else"}}"#;
        let error = decode::<Request>(newer).unwrap_err().to_string();
        assert!(error.contains("different versions"), "{error}");
        for wrong in [
            &b""[..],
            b"{}",
            b"{\"version\":4,\"message\":\"save_all\"}",
            b"\xff",
        ] {
            assert!(decode::<Request>(wrong).is_err());
        }
    }
}
