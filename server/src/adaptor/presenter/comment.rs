use serde::{Deserialize, Serialize};

use crate::domain::comment as domain;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReviewThreadStateDto {
    Open,
    Resolved,
}

impl From<&domain::State> for ReviewThreadStateDto {
    fn from(state: &domain::State) -> Self {
        match state {
            domain::State::Open => Self::Open,
            domain::State::Resolved => Self::Resolved,
        }
    }
}

impl From<ReviewThreadStateDto> for domain::State {
    fn from(state: ReviewThreadStateDto) -> Self {
        match state {
            ReviewThreadStateDto::Open => Self::Open,
            ReviewThreadStateDto::Resolved => Self::Resolved,
        }
    }
}

impl TryFrom<domain::ReviewHistoryEntry>
    for crate::adaptor::presenter::client::ReviewHistoryEntryDto
{
    type Error = String;
    fn try_from(value: domain::ReviewHistoryEntry) -> Result<Self, String> {
        use crate::adaptor::presenter::client as wire;
        use wire::review_history_entry_dto::Entry;
        let actor = |actor| wire::ReviewActorWireDto::try_from(actor);
        Ok(Self {
            entry: Some(match value {
                domain::ReviewHistoryEntry::ThreadCreated {
                    id,
                    thread_id,
                    comment_id,
                    actor: author,
                    target,
                    content,
                    metadata,
                    at,
                } => Entry::ThreadCreated(wire::ReviewHistoryThreadCreatedDto {
                    id,
                    thread_id,
                    comment_id,
                    actor: Some(actor(author)?),
                    target: Some(wire::ReviewTargetWireDto::try_from(target)?),
                    content,
                    metadata: wire_metadata(&metadata),
                    at,
                }),
                domain::ReviewHistoryEntry::CommentAppended {
                    id,
                    thread_id,
                    comment_id,
                    actor: author,
                    content,
                    metadata,
                    at,
                } => Entry::CommentAppended(wire::ReviewHistoryCommentAppendedDto {
                    id,
                    thread_id,
                    comment_id,
                    actor: Some(actor(author)?),
                    content,
                    metadata: wire_metadata(&metadata),
                    at,
                }),
                domain::ReviewHistoryEntry::ThreadResolved {
                    id,
                    thread_id,
                    actor: author,
                    outcome,
                    summary,
                    at,
                } => Entry::ThreadResolved(wire::ReviewHistoryThreadResolvedDto {
                    id,
                    thread_id,
                    actor: Some(actor(author)?),
                    outcome,
                    summary,
                    at,
                }),
            }),
        })
    }
}

pub(super) fn wire_metadata(
    metadata: &domain::Metadata,
) -> std::collections::HashMap<String, super::client::ThreadMetadataValue> {
    use super::client::{thread_metadata_value::Variant, ThreadMetadataValue};
    metadata
        .iter()
        .map(|(key, value)| {
            let variant = match value {
                domain::MetadataValue::Text(text) => Variant::Text(text.clone()),
                domain::MetadataValue::Boolean(flag) => Variant::Boolean(*flag),
                domain::MetadataValue::Integer(number) => Variant::Integer(*number),
            };
            (
                key.to_owned(),
                ThreadMetadataValue {
                    variant: Some(variant),
                },
            )
        })
        .collect()
}

pub(crate) fn parse_metadata(raw: &str) -> serde_json::Result<domain::Metadata> {
    use serde_json::value::RawValue;
    use std::collections::BTreeMap;

    struct Scalar(domain::MetadataValue);
    impl<'de> Deserialize<'de> for Scalar {
        fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
            use domain::MetadataValue::*;
            use serde::de::Error;
            let raw = <&RawValue>::deserialize(input)?.get();
            Ok(Self(match raw {
                "true" => Boolean(true),
                "false" => Boolean(false),
                text if text.starts_with('"') => {
                    Text(serde_json::from_str(text).map_err(D::Error::custom)?)
                }
                number => Integer(number.parse().map_err(D::Error::custom)?),
            }))
        }
    }

    let entries = serde_json::from_str::<BTreeMap<String, Scalar>>(raw)?;
    Ok(entries
        .into_iter()
        .map(|(key, value)| (key, value.0))
        .collect())
}

pub(super) fn encode_metadata(metadata: &domain::Metadata) -> String {
    struct Borrowed<'a>(&'a domain::Metadata);
    impl Serialize for Borrowed<'_> {
        fn serialize<S: serde::Serializer>(&self, output: S) -> Result<S::Ok, S::Error> {
            use domain::MetadataValue::*;
            use serde::ser::SerializeMap;
            let mut map = output.serialize_map(None)?;
            for (key, value) in self.0.iter() {
                match value {
                    Text(text) => map.serialize_entry(key, text)?,
                    Boolean(flag) => map.serialize_entry(key, flag)?,
                    Integer(number) => map.serialize_entry(key, number)?,
                }
            }
            map.end()
        }
    }
    serde_json::to_string(&Borrowed(metadata)).expect("string keys and scalar values")
}
