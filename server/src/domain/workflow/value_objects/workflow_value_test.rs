use super::*;

#[test]
fn integer_conversion_preserves_range() {
    for value in [i64::MIN, -1, 0, i64::MAX] {
        let integer = WorkflowValue::Integer(value.into());
        assert_eq!(integer.as_i64(), Some(value));
        assert_eq!(integer.as_u64(), u64::try_from(value).ok());
        assert!(integer.is_integer() && integer.is_number());
    }
    let max = WorkflowValue::Integer(u64::MAX.into());
    assert_eq!(max.as_i64(), None);
    assert_eq!(max.as_u64(), Some(u64::MAX));
}

#[test]
fn number_accepts_only_finite_values() {
    for value in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert!(FiniteNumber::new(value).is_none());
    }
    let number = FiniteNumber::new(1.5).unwrap();
    assert_eq!(number.get(), 1.5);
    let number = WorkflowValue::Number(number);
    assert!(number.is_number());
    assert!(!number.is_integer());
}

#[test]
fn object_updates_leave_the_original_intact() {
    let empty = WorkflowValue::empty_object();
    let value = empty
        .with_field("ok", WorkflowValue::Boolean(true))
        .unwrap();
    assert!(empty.get("ok").is_none());
    assert_eq!(value.get("ok").and_then(WorkflowValue::as_bool), Some(true));
    assert!(WorkflowValue::Null.with_field("ok", value).is_none());
}

#[test]
fn json_text_orders_fields_and_escapes_strings() {
    let text = WorkflowValue::String("日\n\"".into());
    let list = WorkflowValue::List(vec![text.clone(), WorkflowValue::Null]);
    assert_eq!(list.as_list().unwrap()[0].as_str(), Some("日\n\""));
    let value = WorkflowValue::empty_object()
        .with_field("z", list)
        .unwrap()
        .with_field("a", WorkflowValue::Boolean(false))
        .unwrap();
    assert_eq!(text.to_reference_text(), "日\n\"");
    assert_eq!(
        value.to_compact_json_text(),
        r#"{"a":false,"z":["日\n\"",null]}"#
    );
    assert_eq!(
        value.to_pretty_json_text(),
        "{\n  \"a\": false,\n  \"z\": [\n    \"日\\n\\\"\",\n    null\n  ]\n}"
    );
}
