//! The JSON rules that `serde_json` does not enforce by itself. They hold for the
//! whole text, unknown members included, so that every reader agrees on what it
//! says and can write it again.

use crate::MAX_INTEGER;
use serde::de::{
    DeserializeOwned, DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// How many arrays and objects may enclose each other in a frame.
pub(crate) const FRAME: u32 = 64;
/// The same for an event or a command, which a frame encloses.
pub(crate) const ENCLOSED: u32 = FRAME - 1;

pub(crate) fn read<'de, D: Deserializer<'de>>(
    deserializer: D,
    levels: u32,
) -> Result<Box<RawValue>, D::Error> {
    let text = Box::<RawValue>::deserialize(deserializer)?;
    check(&text, levels).map_err(D::Error::custom)?;
    Ok(text)
}

pub(crate) fn check(text: &RawValue, levels: u32) -> serde_json::Result<()> {
    Strict { levels }.deserialize(&mut serde_json::Deserializer::from_str(text.get()))
}

/// The members of an object, unread.
pub(crate) type Members = BTreeMap<String, Box<RawValue>>;

pub(crate) fn optional<T: DeserializeOwned, E: Error>(
    members: &mut Members,
    name: &'static str,
) -> Result<Option<T>, E> {
    members
        .remove(name)
        .map(|raw| serde_json::from_str(raw.get()))
        .transpose()
        .map_err(|error| E::custom(format_args!("{name}: {error}")))
}

pub(crate) fn required<T: DeserializeOwned, E: Error>(
    members: &mut Members,
    name: &'static str,
) -> Result<T, E> {
    optional(members, name)?.ok_or_else(|| E::missing_field(name))
}

/// Reads a type that this crate also writes.
///
/// `serde` takes an array for an object with fixed members and goes by their
/// order. No other reader does. So the text must have an object wherever this
/// crate would write one.
pub(crate) fn parse<T: DeserializeOwned + Serialize>(text: &RawValue) -> serde_json::Result<T> {
    let value: T = serde_json::from_str(text.get())?;
    let (read, written) = (
        serde_json::from_str(text.get())?,
        serde_json::to_value(&value)?,
    );
    if !has_its_objects(&read, &written) {
        return Err(Error::custom("an array stands where an object belongs"));
    }
    Ok(value)
}

fn has_its_objects(read: &Value, written: &Value) -> bool {
    match (read, written) {
        (Value::Object(read), Value::Object(written)) => written.iter().all(|(name, written)| {
            let read = read.get(name);
            read.is_none_or(|read| has_its_objects(read, written))
        }),
        (_, Value::Object(_)) => false,
        (Value::Array(read), Value::Array(written)) => {
            let mut pairs = read.iter().zip(written);
            pairs.all(|(read, written)| has_its_objects(read, written))
        }
        _ => true,
    }
}

#[derive(Clone, Copy)]
struct Strict {
    /// How many more levels may follow.
    levels: u32,
}

impl Strict {
    fn inner<E: Error>(self) -> Result<Self, E> {
        let levels = self.levels.checked_sub(1);
        let levels = levels.ok_or_else(|| E::custom("too many levels"))?;
        Ok(Self { levels })
    }
}

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

/// `null` and any number that is not an integer have no method here, so they are
/// errors.
impl<'de> Visitor<'de> for Strict {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string, an integer, a boolean, an array or an object")
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: Error>(self, number: u64) -> Result<(), E> {
        if number > MAX_INTEGER {
            return Err(E::custom("an integer is out of range"));
        }
        Ok(())
    }

    fn visit_i64<E: Error>(self, number: i64) -> Result<(), E> {
        self.visit_u64(number.unsigned_abs())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut array: A) -> Result<(), A::Error> {
        let inner = self.inner()?;
        while array.next_element_seed(inner)?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<(), A::Error> {
        let inner = self.inner()?;
        let mut names = BTreeSet::new();
        while let Some(name) = object.next_key::<String>()? {
            if !name.is_ascii() {
                return Err(A::Error::custom("a member name is not ASCII"));
            }
            if !names.insert(name) {
                return Err(A::Error::custom("a member name is repeated"));
            }
            object.next_value_seed(inner)?;
        }
        Ok(())
    }
}
