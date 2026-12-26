/// What the sun and the Earth's magnetic field are doing, as NOAA's Space
/// Weather Prediction Center reports it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceWeather {
    /// Solar flux at 10.7 cm, in solar flux units: about 65 with a quiet
    /// sun, over 200 with a very active one. More of it lifts the highest
    /// frequency the ionosphere returns.
    pub solar_flux: f64,
    /// Planetary K index, 0 to 9: how disturbed the magnetic field is.
    /// From about 5 the high bands suffer, most at high latitudes.
    pub kp: f64,
    /// Radio blackout on NOAA's scale, 0 to 5: X-ray flares that wipe out
    /// the low bands on the sunlit side of the Earth.
    pub radio_blackout: u8,
    /// Solar radiation storm, 0 to 5: absorption over the poles.
    pub radiation_storm: u8,
    /// Geomagnetic storm, 0 to 5.
    pub geomagnetic_storm: u8,
}

impl SpaceWeather {
    /// The smoothed sunspot number R that goes with the solar flux F: the
    /// usual fit F = 63.7 + 0.728 R + 0.00089 R², solved for R.
    pub fn sunspot_number(&self) -> f64 {
        (33.52 * (85.12 + self.solar_flux).max(0.0).sqrt() - 408.99).max(0.0)
    }

    /// The conditions in a line: "flux 105, Kp 2.3, no storms".
    pub fn summary(&self) -> String {
        let mut storms = Vec::new();
        if self.radio_blackout > 0 {
            storms.push(format!("radio blackout R{}", self.radio_blackout));
        }
        if self.radiation_storm > 0 {
            storms.push(format!("radiation storm S{}", self.radiation_storm));
        }
        if self.geomagnetic_storm > 0 {
            storms.push(format!("geomagnetic storm G{}", self.geomagnetic_storm));
        }
        let storms = if storms.is_empty() {
            "no storms".to_string()
        } else {
            storms.join(", ")
        };
        format!(
            "solar flux {:.0}, Kp {:.1}, {storms}",
            self.solar_flux, self.kp
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sunspots_go_with_the_flux() {
        let weather = |solar_flux| SpaceWeather {
            solar_flux,
            kp: 2.0,
            radio_blackout: 0,
            radiation_storm: 0,
            geomagnetic_storm: 0,
        };
        assert!(weather(67.0).sunspot_number() < 5.0);
        let moderate = weather(105.0).sunspot_number();
        assert!((50.0..65.0).contains(&moderate), "{moderate}");
        let high = weather(200.0).sunspot_number();
        assert!((150.0..165.0).contains(&high), "{high}");
        assert_eq!(
            weather(105.0).summary(),
            "solar flux 105, Kp 2.0, no storms"
        );
        let mut stormy = weather(180.0);
        stormy.radio_blackout = 2;
        stormy.geomagnetic_storm = 1;
        assert!(
            stormy
                .summary()
                .ends_with("radio blackout R2, geomagnetic storm G1")
        );
    }
}
