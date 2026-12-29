use super::*;

#[test]
fn reject_a_whole_bad_page_without_consuming_the_cursor() {
    let step = json!({"kind":"runs", "text":"ok"});
    for bad in [
        json!({"steps":[], "next":9,"more":false}),
        json!({"steps":[], "next":10,"more":true}),
        json!({"steps":[step], "next":10,"more":false}),
        json!({"steps":[step,{"kind":"prompt","text":"x"}], "next":11,"more":false}),
        json!({"steps":[{"kind":"runs","text":"x".repeat(6001)}], "next":11,"more":false}),
        json!({"steps":vec![step.clone();129], "next":11,"more":false}),
        json!({"steps":vec![json!({"kind":"runs","text":"a".repeat(6000)});100], "next":11,"more":false}),
        json!({"steps":[step], "next":11,"more":false,"session":"other"}),
    ] {
        assert!(Page::checked(bad, 10).is_none());
    }
    let full = json!({"steps":vec![step;128], "next":11,"more":true});
    assert!(Page::checked(full, 10).is_some());
    let wide = json!({"steps":[{"kind":"prints","text":"á".repeat(6000)}], "next":12,"more":false});
    assert!(Page::checked(wide, 11).is_some());
}
