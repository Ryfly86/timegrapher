//! The words of the caveats about window sides left out of the amplitude
//! (#1738, #2641), and when a reading carries the one for drops not apart,
//! split from `measure` by concern.

use super::{plural, Caveat};

/// [`Caveat::FaintSidesWithheld`] as a sentence, for `sides` sides in
/// `windows` windows (Hugh's words on #1800).
pub(crate) fn faint_sides_text(sides: usize, windows: usize) -> String {
    let share = crate::amplitude::FAINT_SOUND_MAX_SHARE;
    let they = if sides == 1 { "It is" } else { "They are" };
    let whose = if windows == 1 {
        "that window's"
    } else {
        "those windows'"
    };
    format!(
        "{sides} side{} in {windows} window{} had an unlock sound too faint to tell from \
         noise: under {share:.2} of that side's usual level nearby. {they} left out of \
         {whose} amplitude and beat error.",
        plural(sides),
        plural(windows),
    )
}

/// [`Caveat::DropNotApart`] as a sentence, for `sides` sides in `windows`
/// windows (#2641, Hugh 81's words).
pub(crate) fn not_apart_text(sides: usize, windows: usize) -> String {
    let they = if sides == 1 { "It is" } else { "They are" };
    let count = if sides == 1 {
        "its unlock still counts"
    } else {
        "their unlocks still count"
    };
    let whose = if windows == 1 {
        "that window's"
    } else {
        "those windows'"
    };
    format!(
        "{sides} side{} in {windows} window{} had a drop that could not be told apart from \
         the sound before it. {they} left out of {whose} amplitude, but {count} for the \
         beat error.",
        plural(sides),
        plural(windows),
    )
}

/// Whether most of one side's `amplitude_windows` had a drop not apart
/// from the sound before it, and if so [`Caveat::DropNotApart`] with every
/// such side and window (#2641, Norm's ruling).
pub(crate) fn drop_not_apart(
    amplitude_windows: &[&crate::amplitude::AmplitudeWindow],
) -> Option<Caveat> {
    let apart = amplitude_windows
        .iter()
        .map(|w| w.not_apart().map(|e| e.is_some()));
    let per_side = [0, 1].map(|k| apart.clone().filter(|a| a[k]).count());
    let n = amplitude_windows.len();
    let sides = per_side[0] + per_side[1];
    let windows = apart.filter(|a| a.contains(&true)).count();
    per_side
        .iter()
        .any(|&c| 2 * c > n)
        .then_some(Caveat::DropNotApart { sides, windows })
}

#[cfg(test)]
mod tests {
    use super::Caveat;

    /// Hugh 81's words for a drop not apart, whole, for one side and for
    /// many (#2641).
    #[test]
    fn a_drop_not_apart_is_worded_with_its_count() {
        let one = Caveat::DropNotApart {
            sides: 1,
            windows: 1,
        };
        let many = Caveat::DropNotApart {
            sides: 197,
            windows: 197,
        };
        assert_eq!(
            one.short(52.0, 0).as_deref(),
            Some("1 side left out, drop not distinct")
        );
        assert_eq!(
            many.short(52.0, 0).as_deref(),
            Some("197 sides left out, drop not distinct")
        );
        assert_eq!(
            one.long(None).as_deref(),
            Some(
                "1 side in 1 window had a drop that could not be told apart from the sound \
                 before it. It is left out of that window's amplitude, but its unlock still \
                 counts for the beat error."
            )
        );
        assert_eq!(
            many.long(None).as_deref(),
            Some(
                "197 sides in 197 windows had a drop that could not be told apart from the \
                 sound before it. They are left out of those windows' amplitude, but their \
                 unlocks still count for the beat error."
            )
        );
    }
}
