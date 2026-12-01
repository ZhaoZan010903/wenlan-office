#[derive(Clone, Debug, PartialEq)]
pub enum Threshold {
    Minimum,
    Maximum,
    Number(f64),
    Percent(f64),
    Percentile(f64),
}
#[derive(Clone, Debug, PartialEq)]
pub struct ColorScale {
    pub distribution: Distribution,
    pub stops: Vec<(Threshold, [u8; 3])>,
    pub resolved: Vec<(f64, [u8; 3])>,
}
/// Value multiplicities allow incremental min/max and percentile refreshes
/// without rescanning the sheet's cells. Keys preserve IEEE numeric order.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Distribution {
    bins: std::collections::BTreeMap<u64, usize>,
    count: usize,
}
impl Distribution {
    fn key(n: f64) -> u64 {
        let b = n.to_bits();
        if b >> 63 == 0 { b ^ (1 << 63) } else { !b }
    }
    fn value(b: u64) -> f64 {
        f64::from_bits(if b >> 63 == 0 { !b } else { b ^ (1 << 63) })
    }
    pub fn update(&mut self, old: Option<f64>, new: Option<f64>) {
        if old == new {
            return;
        }
        if let Some(v) = old.filter(|v| v.is_finite()) {
            let k = Self::key(v);
            if let Some(n) = self.bins.get_mut(&k) {
                *n -= 1;
                self.count -= 1;
                if *n == 0 {
                    self.bins.remove(&k);
                }
            }
        }
        if let Some(v) = new.filter(|v| v.is_finite()) {
            *self.bins.entry(Self::key(v)).or_default() += 1;
            self.count += 1;
        }
    }
    fn select(&self, mut i: usize) -> f64 {
        for (&k, &n) in &self.bins {
            if i < n {
                return Self::value(k);
            }
            i -= n;
        }
        0.
    }
}
impl ColorScale {
    pub fn resolve(&mut self, values: impl Iterator<Item = f64>) {
        self.distribution = Distribution::default();
        for v in values {
            self.distribution.update(None, Some(v));
        }
        self.refresh();
    }
    pub fn update_values(&mut self, before: Option<f64>, after: Option<f64>) {
        self.distribution.update(before, after);
    }
    pub fn refresh(&mut self) {
        self.resolved.clear();
        let d = &self.distribution;
        let (Some((&lo, _)), Some((&hi, _))) = (d.bins.first_key_value(), d.bins.last_key_value())
        else {
            return;
        };
        let (min, max) = (Distribution::value(lo), Distribution::value(hi));
        for (stop, color) in &self.stops {
            let value = match *stop {
                Threshold::Minimum => min,
                Threshold::Maximum => max,
                Threshold::Number(v) => v,
                Threshold::Percent(p) => min + (max - min) * p.clamp(0., 100.) / 100.,
                Threshold::Percentile(p) => {
                    let index = (d.count - 1) as f64 * p.clamp(0., 100.) / 100.;
                    let a = d.select(index.floor() as usize);
                    a + (d.select(index.ceil() as usize) - a) * index.fract()
                }
            };
            self.resolved.push((value, *color));
        }
    }
    pub fn color(&self, v: f64) -> Option<[u8; 3]> {
        let &(first, color) = self.resolved.first()?;
        if v <= first {
            return Some(color);
        }
        for w in self.resolved.windows(2) {
            let ((low, a), (high, b)) = (w[0], w[1]);
            if v <= high && high > low {
                let ratio = (v - low) / (high - low);
                return Some(std::array::from_fn(|i| {
                    (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * ratio).round() as u8
                }));
            }
        }
        self.resolved.last().map(|p| p.1)
    }
}
