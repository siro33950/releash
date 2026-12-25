use crate::domain::comment::{Metadata, MetadataValue};
use serde::{Deserialize, Deserializer, Serializer};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar {
    Text(String),
    Boolean(bool),
    Integer(i64),
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Metadata, D::Error> {
    let values = BTreeMap::<String, Scalar>::deserialize(input)?;
    Ok(values
        .into_iter()
        .map(|(key, value)| {
            let value = match value {
                Scalar::Text(text) => MetadataValue::Text(text),
                Scalar::Boolean(flag) => MetadataValue::Boolean(flag),
                Scalar::Integer(number) => MetadataValue::Integer(number),
            };
            (key, value)
        })
        .collect())
}

pub(super) fn serialize<S: Serializer>(metadata: &Metadata, output: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut map = output.serialize_map(None)?;
    for (key, value) in metadata.iter() {
        match value {
            MetadataValue::Text(text) => map.serialize_entry(key, text)?,
            MetadataValue::Boolean(flag) => map.serialize_entry(key, flag)?,
            MetadataValue::Integer(number) => map.serialize_entry(key, number)?,
        }
    }
    map.end()
}
