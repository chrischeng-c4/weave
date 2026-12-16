//! Pickers showcase section: modal date picker, docked date picker, date range picker,
//! and dial time picker.

use weave::{View, view};
use weave_surface::{
    CalendarDate, CardContent, CardKind, CardOptions, DatePickerOptions, DateRangePickerOptions,
    DockedDatePickerOptions, TimeClockFormat, TimePickerMode, TimePickerOptions, card, date_picker,
    date_range_picker, docked_date_picker, time_picker,
};

pub fn pickers_card() -> View {
    let d_start = CalendarDate::new(2026, 12, 16).unwrap();
    let d_end = CalendarDate::new(2026, 12, 20).unwrap();

    let modal_dp = date_picker(
        DatePickerOptions::new("console-date-picker", "deploy_date", "Deploy date")
            .value(d_start)
            .min(CalendarDate::new(2026, 12, 1).unwrap())
            .max(CalendarDate::new(2026, 12, 31).unwrap()),
    );
    let docked_dp = docked_date_picker(
        DockedDatePickerOptions::new("console-docked-date", "due_date", "Maintenance due")
            .value(d_start),
    );
    let range_dp = date_range_picker(
        DateRangePickerOptions::new(
            "console-date-range",
            "win_start",
            "win_end",
            "Freeze window",
        )
        .range(Some(d_start), Some(d_end)),
    );
    let clock_tp = time_picker(
        TimePickerOptions::new("console-time-picker", "cutoff_time", "Cutoff time")
            .mode(TimePickerMode::Dial)
            .format(TimeClockFormat::Hour12)
            .time(14, 30)
            .supporting_text("Local timezone"),
    );

    card(
        CardOptions::new("pickers-40-card")
            .kind(CardKind::Outlined)
            .heading_level(2),
        CardContent::new()
            .title("Pickers (Date, Docked, Date Range & Time)")
            .body(view! {
                <div class="console-grid">
                    {modal_dp}
                    {docked_dp}
                    {range_dp}
                    {clock_tp}
                </div>
            }),
    )
    .unwrap()
}
