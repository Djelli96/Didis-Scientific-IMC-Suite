//! Characteristic/power curves from synchronized measured X/Y channels.
use crate::data::{Channel, align_pair};
use crate::report::{AnalysisOutput, PlotSpec, Series, SeriesStyle, Table};
use anyhow::{Result, ensure};

#[derive(Clone, Debug)]
pub struct CurveBin {
    pub x_mean: f64,
    pub y_mean: f64,
    pub y_min: f64,
    pub y_max: f64,
    pub stddev: f64,
    pub count: usize,
}

/// Aggregate all points. Plot thinning never affects the bin statistics.
pub fn bins(x: &[f64], y: &[f64], count: usize) -> Result<Vec<CurveBin>> {
    ensure!(
        (2..=1000).contains(&count),
        tr!("Die Klassenanzahl muss zwischen 2 und 1000 liegen", "Bin count must be between 2 and 1000")
    );
    ensure!(x.len() == y.len(), tr!("X- und Y-Werte sind unterschiedlich lang", "X/Y lengths differ"));
    let (xmin, xmax) = x
        .iter()
        .zip(y)
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (&x, _)| (a.min(x), b.max(x)));
    ensure!(
        xmin.is_finite() && xmax > xmin,
        "{}",
        tr!(
            "Der X-Kanal benötigt mindestens zwei verschiedene gültige Werte",
            "The X channel requires at least two distinct valid values"
        )
    );
    // Online means/variance avoid cancellation for signals with large DC offsets.
    let mut acc = vec![(0usize, 0.0, 0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY); count];
    for (&x, &y) in x.iter().zip(y).filter(|(x, y)| x.is_finite() && y.is_finite()) {
        let k = (((x - xmin) / (xmax - xmin) * count as f64) as usize).min(count - 1);
        let (n, mx, my, m2, lo, hi) = &mut acc[k];
        *n += 1;
        *mx += (x - *mx) / *n as f64;
        let d = y - *my;
        *my += d / *n as f64;
        *m2 += d * (y - *my);
        *lo = lo.min(y);
        *hi = hi.max(y);
    }
    Ok(acc
        .into_iter()
        .filter(|a| a.0 > 0)
        .map(|(n, x, y, m2, lo, hi)| CurveBin {
            x_mean: x,
            y_mean: y,
            y_min: lo,
            y_max: hi,
            stddev: if n > 1 { (m2 / (n - 1) as f64).max(0.0).sqrt() } else { 0.0 },
            count: n,
        })
        .collect())
}

fn aligned_values(x: &Channel, y: &Channel) -> Result<(Vec<f64>, Vec<f64>)> {
    if x.x == y.x && x.len() == y.len() && crate::data::trigger_time_offset(x, y)? == 0.0 {
        Ok(x.values
            .iter()
            .copied()
            .zip(y.values.iter().copied())
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .unzip())
    } else {
        let (x, y, _) = align_pair(x, y)?;
        Ok((x, y))
    }
}

/// X = independent measured quantity (speed/wind), Y = response (e.g. power).
pub fn analysis(x: &Channel, y: &Channel, count: usize) -> Result<AnalysisOutput> {
    ensure!(
        x.x_is_time && y.x_is_time,
        "{}",
        tr!(
            "Die Kennlinie benötigt zeitbasierte Messkanäle",
            "The characteristic curve requires time-based measurement channels"
        )
    );
    let (xs, ys) = aligned_values(x, y)?;
    let b = bins(&xs, &ys, count)?;
    let mut out = AnalysisOutput::new(
        tr!("Kennlinien", "Characteristic curves"),
        tr!("Leistungskennlinie / XY", "Power curve / XY"),
        format!("{} → {}", x.label(), y.label()),
    );
    let mut table = Table::new(
        tr!("Klassenmittelwerte", "Bin averages"),
        &[
            &x.label(),
            &y.label(),
            tr!("Minimum Y", "Minimum Y"),
            tr!("Maximum Y", "Maximum Y"),
            tr!("Standardabweichung Y", "Y standard deviation"),
            tr!("Anzahl", "Count"),
        ],
    );
    for v in &b {
        table.push(vec![
            v.x_mean.into(),
            v.y_mean.into(),
            v.y_min.into(),
            v.y_max.into(),
            v.stddev.into(),
            v.count.into(),
        ]);
    }
    out.tables.push(table);
    let stride = xs.len().div_ceil(10_000).max(1);
    let mut indexes: Vec<_> = (0..xs.len()).step_by(stride).collect();
    // Keep global output extremes visible even in a large point cloud.
    for maximum in [false, true] {
        if let Some((i, _)) = ys
            .iter()
            .enumerate()
            .min_by(|a, b| if maximum { b.1.total_cmp(a.1) } else { a.1.total_cmp(b.1) })
        {
            indexes.push(i);
        }
    }
    indexes.sort_unstable();
    indexes.dedup();
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Powercurve – {} über {}", "Power curve – {} versus {}", y.name, x.name),
        x.label(),
        y.label(),
        vec![
            Series::line(
                tr!("Messpunkte", "Measured points"),
                indexes.iter().map(|&i| xs[i]).collect(),
                indexes.iter().map(|&i| ys[i]).collect(),
            )
            .with_style(SeriesStyle::Points),
            Series::line(
                tr!("Klassenmittel", "Bin average"),
                b.iter().map(|v| v.x_mean).collect(),
                b.iter().map(|v| v.y_mean).collect(),
            ),
            Series::line(
                tr!("Minimum", "Minimum"),
                b.iter().map(|v| v.x_mean).collect(),
                b.iter().map(|v| v.y_min).collect(),
            ),
            Series::line(
                tr!("Maximum", "Maximum"),
                b.iter().map(|v| v.x_mean).collect(),
                b.iter().map(|v| v.y_max).collect(),
            ),
        ],
    ));
    out.summary.push(tr_fmt!(
        "{} zeitlich zugeordnete Messpunkte, {} belegte Klassen. Alle Punkte gehen in die Statistik ein.",
        "{} time-aligned samples, {} occupied bins. All points contribute to the statistics.",
        xs.len(),
        b.len()
    ));
    if x.x != y.x || x.len() != y.len() || crate::data::trigger_time_offset(x, y)? != 0.0 {
        out.summary.push(
            tr!(
                "Unterschiedliche Zeitraster wurden über den gemeinsamen Messbereich linear interpoliert.",
                "Different time grids were linearly interpolated over their common interval."
            )
            .into(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characteristic_bin_validation_is_localized() {
        let error = bins(&[0.0], &[1.0], 1).unwrap_err();
        assert_eq!(
            error.to_string(),
            tr!("Die Klassenanzahl muss zwischen 2 und 1000 liegen", "Bin count must be between 2 and 1000")
        );
    }
    #[test]
    fn binned_power_curve_uses_all_samples_and_includes_right_edge() {
        let b = bins(&[0.0, 0.1, 1.0, 1.1, 2.0], &[0.0, 2.0, 10.0, 14.0, 20.0], 2).unwrap();
        assert_eq!(b.iter().map(|v| v.count).sum::<usize>(), 5);
        assert_eq!(b[0].y_mean, 1.0);
        assert_eq!(b[1].y_max, 20.0);
    }
    #[test]
    fn constant_axis_and_mismatched_arrays_are_rejected() {
        assert!(bins(&[1.0, 1.0], &[2.0, 3.0], 5).is_err());
        assert!(bins(&[1.0], &[], 5).is_err());
    }
    #[test]
    fn matching_irregular_time_axes_keep_original_measurement_pairs() {
        let make = |values| Channel {
            name: "channel".into(),
            unit: "W".into(),
            comment: String::new(),
            values,
            x: crate::data::XAxis::Explicit(vec![0.0, 0.001, 100.0]),
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata: Default::default(),
        };
        let x = make(vec![1.0, 2.0, 3.0]);
        let y = make(vec![10.0, 900.0, 30.0]);
        let (a, b) = aligned_values(&x, &y).unwrap();
        assert_eq!(a, x.values);
        assert_eq!(b, y.values);
    }
    #[test]
    fn nonfinite_pairs_are_excluded_together() {
        let b = bins(&[0.0, 1.0, 2.0, f64::NAN], &[1.0, f64::NAN, 3.0, 4.0], 2).unwrap();
        assert_eq!(b.iter().map(|v| v.count).sum::<usize>(), 2);
    }
}
