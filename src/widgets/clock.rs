//! The two clocks share a single minute-aligned timer and an English calendar.
use crate::{monitor::Monitor, util::class};
use chrono::{Datelike, Local, Months, NaiveDate, Timelike};
use gtk4::{self as gtk, Box as GtkBox, Button, Label, Orientation, glib, prelude::*};
use std::{cell::Cell, rc::Rc, time::Duration};

const WEEK: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

#[derive(PartialEq, Clone)]
pub struct Minute {
    pub time: String,
    pub date: NaiveDate,
}

impl Minute {
    pub fn long_date(&self) -> String {
        self.date.format("%A, %-d %B").to_string()
    }
}

pub fn monitor() -> Monitor<Minute> {
    let data = Monitor::new(|| async {
        let now = Local::now();
        Minute {
            time: now.format("%H:%M").to_string(),
            date: now.date_naive(),
        }
    });
    let timer = data.weak();
    glib::spawn_future_local(async move {
        while let Some(clock) = timer() {
            clock.refresh();
            drop(clock);
            let now = Local::now();
            let millis = now.second() * 1000 + now.nanosecond() / 1_000_000;
            glib::timeout_future(Duration::from_millis(
                60_020u64.saturating_sub(millis.into()).max(50),
            ))
            .await;
        }
    });
    data
}

fn month_cells(month: NaiveDate) -> [NaiveDate; 42] {
    let first = month.with_day(1).unwrap();
    let monday = first - chrono::Duration::days(first.weekday().num_days_from_monday().into());
    std::array::from_fn(|i| monday + chrono::Duration::days(i as i64))
}

fn calendar(data: &Monitor<Minute>) -> gtk::Popover {
    let pop = gtk::Popover::new();
    pop.add_css_class("bar-popover");
    pop.add_css_class("calendar");
    pop.set_has_arrow(false);
    pop.set_position(gtk::PositionType::Left);
    let body = GtkBox::new(Orientation::Vertical, 8);
    let head = GtkBox::new(Orientation::Horizontal, 4);
    let prev = Button::from_icon_name("go-previous-symbolic");
    let next = Button::from_icon_name("go-next-symbolic");
    let month = Label::new(None);
    month.set_hexpand(true);
    month.add_css_class("month");
    prev.set_tooltip_text(Some("Previous month"));
    next.set_tooltip_text(Some("Next month"));
    head.append(&prev);
    head.append(&month);
    head.append(&next);
    body.append(&head);
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(2)
        .row_spacing(2)
        .build();
    for (i, name) in WEEK.iter().enumerate() {
        let day = Label::new(Some(name));
        day.add_css_class("week");
        class(&day, "weekend", i >= 5);
        grid.attach(&day, i as i32, 0, 1, 1);
    }
    let days: Vec<_> = (0..42)
        .map(|i| {
            let label = Label::new(None);
            label.add_css_class("day");
            grid.attach(&label, i % 7, i / 7 + 1, 1, 1);
            label
        })
        .collect();
    body.append(&grid);
    let today = Button::with_label("Today");
    today.add_css_class("today-button");
    body.append(&today);
    pop.set_child(Some(&body));

    let shown = Rc::new(Cell::new(Local::now().date_naive()));
    let display = {
        let shown = shown.clone();
        Rc::new(move |date: NaiveDate| {
            let now = Local::now().date_naive();
            shown.set(date);
            month.set_text(&date.format("%B %Y").to_string());
            for (cell, d) in days.iter().zip(month_cells(date)) {
                cell.set_text(&d.day().to_string());
                class(cell, "outside", d.month() != date.month());
                class(cell, "weekend", d.weekday().num_days_from_monday() >= 5);
                class(cell, "today", d == now);
            }
        })
    };
    for (button, forward) in [(prev, false), (next, true)] {
        let display = display.clone();
        let shown = shown.clone();
        button.connect_clicked(move |_| {
            let current = shown.get();
            let shifted = if forward {
                current.checked_add_months(Months::new(1))
            } else {
                current.checked_sub_months(Months::new(1))
            };
            if let Some(date) = shifted.filter(|d| (1..=9999).contains(&d.year())) {
                display(date);
            }
        });
    }
    let reset = display.clone();
    today.connect_clicked(move |_| reset(Local::now().date_naive()));
    let reset = display.clone();
    pop.connect_map(move |_| reset(Local::now().date_naive()));
    let weak = pop.downgrade();
    data.listen(move |_| {
        if weak.upgrade().is_some_and(|p| p.is_mapped()) {
            display(shown.get());
        }
    });
    pop
}

pub fn create(data: &Monitor<Minute>) -> gtk::MenuButton {
    let menu = gtk::MenuButton::new();
    menu.add_css_class("clock");
    menu.set_direction(gtk::ArrowType::Left);
    menu.set_popover(Some(&calendar(data)));
    let body = GtkBox::new(Orientation::Vertical, 2);
    let time = Label::new(None);
    time.add_css_class("time");
    let date = Label::new(None);
    date.add_css_class("date");
    let day = Label::new(None);
    day.add_css_class("weekday");
    body.append(&day);
    body.append(&time);
    body.append(&date);
    menu.set_child(Some(&body));
    let weak = menu.downgrade();
    data.listen(move |now| {
        let d = now.date;
        day.set_text(&WEEK[d.weekday().num_days_from_monday() as usize].to_uppercase());
        time.set_text(&now.time);
        date.set_text(&d.format("%-d %b").to_string());
        if let Some(menu) = weak.upgrade() {
            menu.set_tooltip_text(Some(&format!(
                "{} {} · Calendar",
                now.long_date(),
                d.year()
            )));
        }
    });
    menu
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn english_dates_do_not_depend_on_the_system_locale() {
        let m = Minute {
            date: NaiveDate::from_ymd_opt(2024, 2, 29).unwrap(),
            time: "12:40".into(),
        };
        assert_eq!(m.long_date(), "Thursday, 29 February");
        assert_eq!(WEEK[0], "Mo");
    }

    #[test]
    fn leap_month_and_six_week_grid_start_on_monday() {
        let feb = month_cells(NaiveDate::from_ymd_opt(2024, 2, 29).unwrap());
        assert_eq!(feb[0], NaiveDate::from_ymd_opt(2024, 1, 29).unwrap());
        assert_eq!(feb[31].day(), 29);
        let dec = month_cells(NaiveDate::from_ymd_opt(2024, 12, 1).unwrap());
        assert_eq!(dec[0].weekday(), chrono::Weekday::Mon);
        assert_eq!(dec[36].day(), 31);
        assert_eq!(dec[41], NaiveDate::from_ymd_opt(2025, 1, 5).unwrap());
    }
}
