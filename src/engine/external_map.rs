use crate::{
    config::{GameConfig, TableRecord},
    parser::{Value, parse_document},
};
use macroquad::prelude::{Rect, Vec2, vec2};

const LOCATION_COUNT: usize = 8;
const ROUTE_COUNT: usize = 4;
const ROUTE_STAGE_COUNT: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ExternalMapButtonLayout {
    pub(super) rect: Rect,
    pub(super) normal: Rect,
    pub(super) focused: Rect,
    pub(super) disabled: Rect,
    pub(super) up: usize,
    pub(super) down: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ExternalMapSystemButtonLayout {
    pub(super) rect: Rect,
    pub(super) normal: Rect,
    pub(super) focused: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ExternalMapLayout {
    pub(super) background_file: String,
    pub(super) sprites_file: String,
    pub(super) buttons: Vec<ExternalMapButtonLayout>,
    pub(super) marker_positions: Vec<Vec2>,
    pub(super) marker_sources: Vec<Rect>,
    pub(super) system_buttons: Vec<ExternalMapSystemButtonLayout>,
    main_locations: [[usize; ROUTE_STAGE_COUNT]; ROUTE_COUNT],
    trial_locations: [[usize; ROUTE_STAGE_COUNT]; ROUTE_COUNT],
}

impl Default for ExternalMapLayout {
    fn default() -> Self {
        let button_rects = [
            Rect::new(66.0, 516.0, 136.0, 88.0),
            Rect::new(236.0, 610.0, 136.0, 88.0),
            Rect::new(196.0, 410.0, 136.0, 88.0),
            Rect::new(419.0, 516.0, 136.0, 88.0),
            Rect::new(889.0, 116.0, 136.0, 88.0),
            Rect::new(948.0, 305.0, 136.0, 88.0),
            Rect::new(693.0, 117.0, 136.0, 88.0),
            Rect::new(239.0, 221.0, 136.0, 88.0),
        ];
        let up = [3, 4, 6, 1, 5, 8, 5, 7];
        let down = [4, 2, 1, 2, 7, 3, 8, 6];
        let buttons = button_rects
            .into_iter()
            .enumerate()
            .map(|(index, rect)| {
                let source_x = index as f32 * 136.0;
                ExternalMapButtonLayout {
                    rect,
                    normal: Rect::new(source_x, 0.0, 136.0, 88.0),
                    focused: Rect::new(source_x, 88.0, 136.0, 88.0),
                    disabled: Rect::new(source_x, 176.0, 136.0, 88.0),
                    up: up[index],
                    down: down[index],
                }
            })
            .collect();
        let marker_positions = [
            (50.0, 394.0),
            (225.0, 489.0),
            (182.0, 290.0),
            (405.0, 394.0),
            (875.0, 1.0),
            (934.0, 184.0),
            (679.0, 0.0),
            (225.0, 101.0),
        ]
        .into_iter()
        .map(|(x, y)| vec2(x, y))
        .collect();
        let marker_sources = (0..ROUTE_COUNT)
            .map(|index| Rect::new(index as f32 * 160.0, 264.0, 160.0, 208.0))
            .collect();
        let system_buttons = [
            (Rect::new(783.0, 677.0, 136.0, 36.0), 264.0),
            (Rect::new(956.0, 677.0, 136.0, 36.0), 300.0),
            (Rect::new(1123.0, 677.0, 136.0, 36.0), 336.0),
        ]
        .into_iter()
        .map(|(rect, source_y)| ExternalMapSystemButtonLayout {
            rect,
            normal: Rect::new(640.0, source_y, 136.0, 36.0),
            focused: Rect::new(776.0, source_y, 136.0, 36.0),
        })
        .collect();
        let locations = [[1, 1, 5], [2, 6, 2], [4, 7, 3], [8, 8, 8]];
        Self {
            background_file: "mw/mapbg".to_owned(),
            sprites_file: "mw/map".to_owned(),
            buttons,
            marker_positions,
            marker_sources,
            system_buttons,
            main_locations: locations,
            trial_locations: locations,
        }
    }
}

impl ExternalMapLayout {
    pub(super) fn from_metadata(config: &GameConfig, composite_source: Option<&str>) -> Self {
        let mut layout = Self::default();
        if let Some(record) = config.ui_map_entry("bg")
            && let Some(file) = record.string("file")
        {
            layout.background_file = file.to_owned();
        }
        for (index, button) in layout.buttons.iter_mut().enumerate() {
            if let Some(record) = config.ui_map_entry(&format!("mp{:02}", index + 1)) {
                apply_location_button(record, button);
                if let Some(file) = record.string("file") {
                    layout.sprites_file = file.to_owned();
                }
            }
        }
        for (index, source) in layout.marker_sources.iter_mut().enumerate() {
            if let Some(record) = config.ui_map_entry(&format!("mpic{:02}", index + 1))
                && let Some(rect) = record_rect(record, "cx", "cy", "cw", "ch")
            {
                *source = rect;
            }
        }
        for (index, button) in layout.system_buttons.iter_mut().enumerate() {
            if let Some(record) = config.ui_map_entry(&format!("mps{:02}", index + 1)) {
                apply_system_button(record, button);
            }
        }
        if let Some(source) = composite_source {
            layout.apply_composite(source);
        }
        layout
    }

    pub(super) fn route_locations(
        &self,
        trial: bool,
    ) -> &[[usize; ROUTE_STAGE_COUNT]; ROUTE_COUNT] {
        if trial {
            &self.trial_locations
        } else {
            &self.main_locations
        }
    }

    fn apply_composite(&mut self, source: &str) {
        let Ok(root) = parse_document(source) else {
            return;
        };
        for (position, value) in self.marker_positions.iter_mut().zip(&root.array) {
            let Value::Table(record) = value else {
                continue;
            };
            if let (Some(x), Some(y)) = (record.number("x"), record.number("y")) {
                *position = vec2(x as f32, y as f32);
            }
        }
        if let Some(locations) = route_locations(root.table("main")) {
            self.main_locations = locations;
        }
        if let Some(locations) = route_locations(root.table("trial")) {
            self.trial_locations = locations;
        }
    }
}

fn apply_location_button(record: &TableRecord, button: &mut ExternalMapButtonLayout) {
    if let Some(rect) = record_rect(record, "x", "y", "w", "h") {
        button.rect = rect;
    }
    if let Some(rect) = record_rect(record, "cx", "cy", "cw", "ch") {
        button.normal = rect;
    }
    if let Some(rect) = record_clip(record, "clip_a") {
        button.focused = rect;
    }
    if let Some(rect) = record_clip(record, "clip_c") {
        button.disabled = rect;
    }
    if let Some(location) = record.string("up").and_then(map_location) {
        button.up = location;
    }
    if let Some(location) = record.string("dw").and_then(map_location) {
        button.down = location;
    }
}

fn apply_system_button(record: &TableRecord, button: &mut ExternalMapSystemButtonLayout) {
    if let Some(rect) = record_rect(record, "x", "y", "w", "h") {
        button.rect = rect;
    }
    if let Some(rect) = record_rect(record, "cx", "cy", "cw", "ch") {
        button.normal = rect;
    }
    if let Some(rect) = record_clip(record, "clip_a") {
        button.focused = rect;
    }
}

fn record_rect(record: &TableRecord, x: &str, y: &str, width: &str, height: &str) -> Option<Rect> {
    Some(Rect::new(
        record_number(record, x)?,
        record_number(record, y)?,
        record_number(record, width)?,
        record_number(record, height)?,
    ))
}

fn record_number(record: &TableRecord, key: &str) -> Option<f32> {
    record
        .integer(key)
        .map(|value| value as f32)
        .or_else(|| record.string(key)?.parse().ok())
}

fn record_clip(record: &TableRecord, key: &str) -> Option<Rect> {
    let values = record
        .string(key)?
        .split(',')
        .map(str::trim)
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    (values.len() == 4).then(|| Rect::new(values[0], values[1], values[2], values[3]))
}

fn map_location(name: &str) -> Option<usize> {
    name.strip_prefix("mp")?
        .parse::<usize>()
        .ok()
        .filter(|location| (1..=LOCATION_COUNT).contains(location))
}

fn route_locations(
    table: Option<&crate::parser::Table>,
) -> Option<[[usize; ROUTE_STAGE_COUNT]; ROUTE_COUNT]> {
    const ROUTES: [&str; ROUTE_COUNT] = ["ruri", "miko", "yuu_", "mina"];
    let table = table?;
    let mut locations = [[0; ROUTE_STAGE_COUNT]; ROUTE_COUNT];
    for (route_index, route) in ROUTES.into_iter().enumerate() {
        let values = &table.table(route)?.array;
        if values.len() < ROUTE_STAGE_COUNT {
            return None;
        }
        for (stage, value) in values.iter().take(ROUTE_STAGE_COUNT).enumerate() {
            let Value::Number(location) = value else {
                return None;
            };
            let location = *location as usize;
            if !(1..=LOCATION_COUNT).contains(&location) {
                return None;
            }
            locations[route_index][stage] = location;
        }
    }
    Some(locations)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured_layout(composite: Option<&str>) -> ExternalMapLayout {
        let table = r#"
            init={system={game_width=1280,game_height=720}}
            csv={ui_map={
                bg={file="custom/background"},
                mp01={file="custom/sprites",x=10,y=20,w=30,h=40,cx="50",cy="60",cw="70",ch="80",clip_a="90,100,110,120",clip_c="130,140,150,160",up="mp08",dw="mp02"},
                mpic01={cx="12",cy="34",cw="56",ch="78"},
                mps01={x=200,y=210,w=220,h=230,cx="240",cy="250",cw="260",ch="270",clip_a="280,290,300,310"}
            }}
        "#;
        let config = GameConfig::from_table_source(table, "synthetic.tbl").unwrap();
        ExternalMapLayout::from_metadata(&config, composite)
    }

    #[test]
    fn table_metadata_controls_external_map_rectangles_clips_and_links() {
        let layout = configured_layout(None);

        assert_eq!(layout.background_file, "custom/background");
        assert_eq!(layout.sprites_file, "custom/sprites");
        assert_eq!(layout.buttons[0].rect, Rect::new(10.0, 20.0, 30.0, 40.0));
        assert_eq!(layout.buttons[0].normal, Rect::new(50.0, 60.0, 70.0, 80.0));
        assert_eq!(
            layout.buttons[0].focused,
            Rect::new(90.0, 100.0, 110.0, 120.0)
        );
        assert_eq!(
            layout.buttons[0].disabled,
            Rect::new(130.0, 140.0, 150.0, 160.0)
        );
        assert_eq!((layout.buttons[0].up, layout.buttons[0].down), (8, 2));
        assert_eq!(layout.marker_sources[0], Rect::new(12.0, 34.0, 56.0, 78.0));
        assert_eq!(
            layout.system_buttons[0].rect,
            Rect::new(200.0, 210.0, 220.0, 230.0)
        );
        assert_eq!(
            layout.system_buttons[0].normal,
            Rect::new(240.0, 250.0, 260.0, 270.0)
        );
        assert_eq!(
            layout.system_buttons[0].focused,
            Rect::new(280.0, 290.0, 300.0, 310.0)
        );
    }

    #[test]
    fn composite_metadata_controls_marker_positions_and_main_trial_routes() {
        let composite = r#"ipt={
            {x=11,y=21},{x=12,y=22},{x=13,y=23},{x=14,y=24},
            {x=15,y=25},{x=16,y=26},{x=17,y=27},{x=18,y=28},
            main={ruri={8,7,6},miko={5,4,3},yuu_={2,1,8},mina={7,6,5}},
            trial={ruri={1,2,3},miko={4,5,6},yuu_={7,8,1},mina={2,3,4}}
        }"#;
        let layout = configured_layout(Some(composite));

        assert_eq!(layout.marker_positions[0], vec2(11.0, 21.0));
        assert_eq!(layout.marker_positions[7], vec2(18.0, 28.0));
        assert_eq!(layout.route_locations(false)[0], [8, 7, 6]);
        assert_eq!(layout.route_locations(false)[3], [7, 6, 5]);
        assert_eq!(layout.route_locations(true)[0], [1, 2, 3]);
        assert_eq!(layout.route_locations(true)[3], [2, 3, 4]);
    }

    #[test]
    fn missing_or_invalid_metadata_preserves_native_raspberry_fallbacks() {
        let defaults = ExternalMapLayout::default();
        let empty = ExternalMapLayout::from_metadata(&GameConfig::default(), None);
        let invalid = ExternalMapLayout::from_metadata(&GameConfig::default(), Some("not a table"));

        assert_eq!(empty, defaults);
        assert_eq!(invalid, defaults);
    }
}
