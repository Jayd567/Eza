//! The time of day and the weather, turned into what lights a scene: where the sun is and how
//! bright and warm it is, the sky's color, the light that comes from everywhere, fog, and rain or
//! snow. Plain numbers, so games and the editor light a level the same way.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    Clear,
    Cloudy,
    Rain,
    Snow,
    Fog,
}

pub const WEATHERS: [Weather; 5] = [Weather::Clear, Weather::Cloudy, Weather::Rain, Weather::Snow, Weather::Fog];

impl Weather {
    pub fn from_name(name: &str) -> Option<Weather> {
        match name.trim().to_ascii_lowercase().as_str() {
            "clear" | "sunny" => Some(Weather::Clear),
            "cloudy" | "clouds" | "overcast" => Some(Weather::Cloudy),
            "rain" | "rainy" => Some(Weather::Rain),
            "snow" | "snowy" => Some(Weather::Snow),
            "fog" | "foggy" | "mist" => Some(Weather::Fog),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Weather::Clear => "clear",
            Weather::Cloudy => "cloudy",
            Weather::Rain => "rain",
            Weather::Snow => "snow",
            Weather::Fog => "fog",
        }
    }
}

/// What falls from the sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fall {
    Nothing,
    Rain,
    Snow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: [f32; 3],
    /// where it starts to show, and where nothing can be seen through it, in meters
    pub start: f32,
    pub end: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// which way the sunlight (or moonlight) travels, length 1
    pub light_dir: [f32; 3],
    pub light_color: [f32; 3],
    /// in lux, like a `light`'s brightness
    pub light_lux: f32,
    pub ambient_color: [f32; 3],
    pub ambient: f32,
    pub sky_color: [f32; 3],
    pub fog: Option<Fog>,
    pub fall: Fall,
    /// how plainly the sun or moon shows in the sky: 1 on a clear day, 0 behind thick cloud
    pub disc: f32,
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// How high the sun is at a time of day, in degrees above the horizon (below it at night).
/// It rises at 6, is highest at noon, and sets at 18.
pub fn sun_height(hours: f64) -> f64 {
    let h = hours.rem_euclid(24.0);
    ((h - 6.0) / 12.0 * std::f64::consts::PI).sin() * 70.0
}

/// The sky at `hours` (0 to 24, 13.5 is half past one) in some weather.
pub fn sky(hours: f64, weather: Weather) -> Sky {
    let h = hours.rem_euclid(24.0);
    let height = sun_height(h) as f32;
    // the sun goes round from the east (+x) through the south (+z) to the west (-x)
    let around = ((h - 6.0) / 12.0 * std::f64::consts::PI) as f32;
    let day = height > -4.0;
    // at night the moon lights the scene from high up, on the far side
    let (el, az) = if day { (height.max(2.0).to_radians(), around) } else { (40f32.to_radians(), around + std::f32::consts::PI) };
    let toward = [az.cos() * el.cos(), el.sin(), az.sin() * el.cos()];
    let light_dir = [-toward[0], -toward[1], -toward[2]];

    // how far into the day: 0 at night, 1 once the sun is well up
    let daylight = ((height + 4.0) / 24.0).clamp(0.0, 1.0);
    // the glow of sunrise and sunset, strongest with the sun on the horizon, gone 12 degrees either side
    let glow = (1.0 - height.abs() / 12.0).clamp(0.0, 1.0);
    // low sun is orange, high sun is white
    let warm = 1.0 - (height / 25.0).clamp(0.0, 1.0);
    let sun_color = mix([1.0, 0.97, 0.92], [1.0, 0.55, 0.3], warm);
    let moon = [0.55, 0.65, 1.0];
    let (mut light_color, mut light_lux) = if day { (sun_color, 600.0 + 9_400.0 * daylight) } else { (moon, 250.0) };

    let noon_sky = [0.42, 0.62, 0.95];
    let dusk_sky = [0.95, 0.55, 0.38];
    let night_sky = [0.015, 0.02, 0.05];
    let mut sky_color = mix(mix(night_sky, noon_sky, daylight), dusk_sky, glow * 0.85);
    let mut ambient = 30.0 + 370.0 * daylight + 260.0 * glow;
    let mut ambient_color = mix([0.5, 0.6, 1.0], sky_color, 0.5);

    let dull = |c: [f32; 3], grey: [f32; 3], t: f32| mix(c, [grey[0] * (0.08 + 0.92 * daylight), grey[1] * (0.08 + 0.92 * daylight), grey[2] * (0.08 + 0.92 * daylight)], t);
    let mut disc = if day { 1.0 } else { 0.3 };
    let (fog, fall) = match weather {
        Weather::Clear => (None, Fall::Nothing),
        Weather::Cloudy => {
            light_lux *= 0.35;
            sky_color = dull(sky_color, [0.62, 0.65, 0.7], 0.8);
            ambient *= 1.1;
            disc *= 0.12;
            (None, Fall::Nothing)
        }
        Weather::Rain => {
            light_lux *= 0.15;
            sky_color = dull(sky_color, [0.36, 0.39, 0.44], 0.95);
            (Some((20.0, 140.0)), Fall::Rain)
        }
        Weather::Snow => {
            light_lux *= 0.3;
            sky_color = dull(sky_color, [0.8, 0.83, 0.88], 0.9);
            ambient *= 1.3;
            (Some((15.0, 110.0)), Fall::Snow)
        }
        Weather::Fog => {
            light_lux *= 0.3;
            sky_color = dull(sky_color, [0.7, 0.72, 0.75], 0.95);
            ambient *= 1.2;
            (Some((2.0, 45.0)), Fall::Nothing)
        }
    };
    if !matches!(weather, Weather::Clear | Weather::Cloudy) {
        disc = 0.0;
    }
    if weather != Weather::Clear {
        // under clouds the light is whiter and comes more from everywhere
        light_color = mix(light_color, [0.9, 0.92, 0.95], 0.5);
        ambient_color = mix(ambient_color, sky_color, 0.6);
    }
    Sky {
        light_dir,
        light_color,
        light_lux,
        ambient_color,
        ambient,
        sky_color,
        fog: fog.map(|(start, end)| Fog { color: sky_color, start, end }),
        fall,
        disc,
    }
}

/// A time like `18.5` as words for a panel: "18:30".
pub fn clock(hours: f64) -> String {
    let m = (hours.rem_euclid(24.0) * 60.0).round() as i64 % (24 * 60);
    format!("{:02}:{:02}", m / 60, m % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_rises_and_sets() {
        assert!(sun_height(6.0).abs() < 1e-9 && sun_height(18.0).abs() < 1e-9);
        assert!((sun_height(12.0) - 70.0).abs() < 1e-9);
        assert!(sun_height(0.0) < 0.0 && sun_height(24.0 + 12.0) > 69.0);
        let noon = sky(12.0, Weather::Clear);
        // the light comes down from above at noon
        assert!(noon.light_dir[1] < -0.9);
        let (dusk, night) = (sky(18.2, Weather::Clear), sky(1.0, Weather::Clear));
        assert!(noon.light_lux > dusk.light_lux && dusk.light_lux > night.light_lux);
        // sunset is warm, noon isn't, and the sky glows orange just after the sun has gone
        assert!(dusk.light_color[2] < 0.5 && noon.light_color[2] > 0.85);
        let after = sky(18.3, Weather::Clear).sky_color;
        assert!(after[0] > 0.35 && after[0] > after[2] * 1.5, "{:?}", after);
        // the night sky is dark
        assert!(night.sky_color.iter().all(|c| *c < 0.1));
        let len = |d: [f32; 3]| (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        for h in 0..24 {
            assert!((len(sky(h as f64, Weather::Clear).light_dir) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn weather_dims_and_fogs() {
        let clear = sky(12.0, Weather::Clear);
        for w in [Weather::Cloudy, Weather::Rain, Weather::Snow, Weather::Fog] {
            assert!(sky(12.0, w).light_lux < clear.light_lux, "{:?}", w);
        }
        assert_eq!(sky(12.0, Weather::Rain).fall, Fall::Rain);
        assert_eq!(sky(12.0, Weather::Snow).fall, Fall::Snow);
        // the sun shows on a clear day, dimly through cloud, and not at all in rain
        assert!(clear.disc == 1.0 && sky(12.0, Weather::Cloudy).disc < 0.5 && sky(12.0, Weather::Rain).disc == 0.0);
        assert!(clear.fog.is_none() && sky(12.0, Weather::Fog).fog.unwrap().end < 50.0);
        for w in WEATHERS {
            assert_eq!(Weather::from_name(w.name()), Some(w));
        }
        assert_eq!(Weather::from_name("Sunny"), Some(Weather::Clear));
        assert_eq!(Weather::from_name("hail"), None);
        assert_eq!(clock(18.5), "18:30");
        assert_eq!(clock(-1.0), "23:00");
    }
}
