use super::{MAP, options, parse_chart};
use crate::converter::{
    chart::{Note, TimingPoint},
    export::make_level,
};
use anyhow::Result;
use serde_json::json;
use std::path::Path;

fn map_with(timing: &str, notes: &str) -> String {
    format!(
        "{}[TimingPoints]\n{timing}\n[HitObjects]\n{notes}\n",
        MAP.split("[TimingPoints]").next().unwrap()
    )
}

#[test]
fn keeps_the_last_uninherited_timing_point_at_the_same_time() -> Result<()> {
    let map = map_with(
        "0,500,4,1,0,100,1,0\n0,300,3,1,0,100,1,0\n0,-50,4,1,0,100,0,0",
        "64,192,300,1,0",
    );
    let chart = parse_chart(String::new(), map.as_bytes())?.unwrap();
    assert_eq!(chart.bpm(), 200.0);
    let level = make_level(&chart, &options(Path::new("")))?;
    assert_eq!(level.init_time_signature.numerator, 3);
    assert_eq!(level.single_notes[0].tick, 480);
    assert!(level.bpm_change_events.is_empty());
    Ok(())
}

#[test]
fn retains_meter_only_changes_without_spurious_tempo_events() -> Result<()> {
    let map = map_with(
        "0,500,4,1,0,100,1,0\n1000,500,3,1,0,100,1,0",
        "64,192,1000,1,0",
    );
    let chart = parse_chart(String::new(), map.as_bytes())?.unwrap();
    let level = serde_json::to_value(make_level(&chart, &options(Path::new("")))?)?;
    assert_eq!(level["BpmChangeEvents"], json!([]));
    assert_eq!(
        level["TimeSignature"],
        json!([{"Tick": 960, "Numerator": 3, "Denominator": 4}])
    );
    Ok(())
}

#[test]
fn handles_negative_notes_and_sub_tick_holds_without_zero_duration() -> Result<()> {
    let map = map_with(
        "0,2000,4,1,0,100,1,0",
        "64,192,-10,1,0\n192,192,0,128,0,1:0:0:0:0:",
    );
    let chart = parse_chart(String::new(), map.as_bytes())?.unwrap();
    let mut options = options(Path::new(""));
    options.offset_ms = 0.0;
    let level = make_level(&chart, &options)?;
    assert_eq!(level.score_offset, -2.0);
    assert!(level.single_notes[0].tick >= 0);
    assert_eq!(level.hold_notes[0].duration, 1);
    Ok(())
}

#[test]
fn rejects_non_finite_offsets_invalid_tempos_and_invalid_holds() -> Result<()> {
    let chart = parse_chart(String::new(), MAP.as_bytes())?.unwrap();
    let mut options = options(Path::new(""));
    for offset in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        options.offset_ms = offset;
        assert!(make_level(&chart, &options).is_err());
    }
    for beat in [
        "0",
        "-500",
        "NaN",
        "inf",
        "0.000000000000000000000000000000000000000000000000000000000000000000001",
    ] {
        let map = map_with(&format!("0,{beat},4,1,0,100,1,0"), "64,192,500,1,0");
        match parse_chart(String::new(), map.as_bytes()) {
            Err(_) => {}
            Ok(Some(chart)) => assert!(make_level(&chart, &super::options(Path::new(""))).is_err()),
            Ok(None) => panic!("invalid 4K timing was silently skipped"),
        }
    }
    for end in ["0", "-1"] {
        let map = map_with(
            "0,500,4,1,0,100,1,0",
            &format!("64,192,0,128,0,{end}:0:0:0:0:"),
        );
        assert!(parse_chart(String::new(), map.as_bytes()).is_err());
    }
    Ok(())
}

#[test]
fn rejects_a_minimum_length_hold_that_would_overflow_the_tick_range() -> Result<()> {
    let mut chart = parse_chart(String::new(), MAP.as_bytes())?.unwrap();
    chart.timing = vec![TimingPoint {
        ms: 0.0,
        beat_ms: 480.0,
        meter: 4,
    }];
    chart.notes = vec![Note {
        ms: f64::from(i32::MAX),
        lane: 2,
        end_ms: Some(f64::from(i32::MAX) + 0.1),
    }];
    assert!(make_level(&chart, &options(Path::new(""))).is_err());
    Ok(())
}

#[test]
fn bounds_invalid_line_diagnostics_without_splitting_unicode() -> Result<()> {
    let timing = format!("0,0,4,1,0,100,1,0,{}", "异常".repeat(10_000));
    let map = map_with(&timing, "64,192,0,1,0");
    let error = parse_chart(String::new(), map.as_bytes()).err().unwrap();
    let i18n = crate::i18n::I18n::load(None);
    let rendered = i18n.error(&error);
    assert!(rendered.chars().count() < 512);
    assert!(rendered.contains('…'));
    Ok(())
}

#[test]
fn round_trips_note_times_through_many_quantized_tempo_changes() -> Result<()> {
    let mut chart = parse_chart(String::new(), MAP.as_bytes())?.unwrap();
    chart.timing = (0..80)
        .map(|index| TimingPoint {
            ms: f64::from(index) * 731.37,
            beat_ms: 200.0 + f64::from((index * 137) % 701),
            meter: 3 + (index % 2) as u32,
        })
        .collect();
    chart.notes = (0..1000)
        .map(|index| Note {
            ms: f64::from(index) * 60.13,
            lane: 2 + (index % 4) as u8,
            end_ms: (index % 3 == 0).then_some(f64::from(index) * 60.13 + 913.71),
        })
        .collect();
    let mut options = options(Path::new(""));
    options.offset_ms = 0.0;
    let level = make_level(&chart, &options)?;
    let to_ms = |tick: i64| {
        let mut time = level.score_offset * 1000.0;
        let mut previous_tick = 0;
        let mut bpm = level.init_bpm.bpm;
        for event in &level.bpm_change_events {
            if event.tick > tick {
                break;
            }
            time += (event.tick - previous_tick) as f64 * 60_000.0 / bpm / 480.0;
            previous_tick = event.tick;
            bpm = event.bpm;
        }
        time + (tick - previous_tick) as f64 * 60_000.0 / bpm / 480.0
    };
    let tolerance = 900.0 / 480.0 + 1e-6;
    for (original, converted) in chart
        .notes
        .iter()
        .filter(|note| note.end_ms.is_none())
        .zip(&level.single_notes)
    {
        assert!((to_ms(converted.tick) - original.ms).abs() <= tolerance);
    }
    for (original, converted) in chart
        .notes
        .iter()
        .filter(|note| note.end_ms.is_some())
        .zip(&level.hold_notes)
    {
        assert!((to_ms(converted.tick) - original.ms).abs() <= tolerance);
        assert!(
            (to_ms(converted.tick + converted.duration) - original.end_ms.unwrap()).abs()
                <= tolerance
        );
    }
    Ok(())
}
