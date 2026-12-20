//! Which items of a list stay where they are when the list is reordered.

/// `old` holds the old position of each kept item, in the new order. Gives
/// `true` for the items of the largest set that is in order already: they stay,
/// and the others move around them. The item at `pinned` is always in the set,
/// because a node that moves loses the focus.
pub(crate) fn stay(old: &[usize], pinned: Option<usize>) -> Vec<bool> {
    // The end of the best run of each length, and the item before each one.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; old.len()];
    // With a pinned item, only items on the right side of it can stay with it.
    let fits = |i: usize| pinned.is_none_or(|pin| i == pin || (i < pin) == (old[i] < old[pin]));
    for i in (0..old.len()).filter(|&i| fits(i)) {
        let length = ends.partition_point(|&end| old[end] < old[i]);
        before[i] = length.checked_sub(1).map(|shorter| ends[shorter]);
        if length == ends.len() {
            ends.push(i);
        } else {
            ends[length] = i;
        }
    }
    let mut kept = vec![false; old.len()];
    let mut next = ends.last().copied();
    while let Some(i) = next {
        kept[i] = true;
        next = before[i];
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::stay;

    /// Every order of the numbers below `len`.
    fn orders(len: usize) -> Vec<Vec<usize>> {
        if len == 0 {
            return vec![Vec::new()];
        }
        let mut all = Vec::new();
        for shorter in orders(len - 1) {
            for at in 0..len {
                let mut order = shorter.clone();
                order.insert(at, len - 1);
                all.push(order);
            }
        }
        all
    }

    fn rises(order: &[usize], chosen: impl Fn(usize) -> bool) -> bool {
        let kept: Vec<usize> = (0..order.len())
            .filter(|&i| chosen(i))
            .map(|i| order[i])
            .collect();
        kept.windows(2).all(|pair| pair[0] < pair[1])
    }

    /// The size of the largest set that can stay, from a search of all sets.
    fn best(order: &[usize], pinned: Option<usize>) -> usize {
        (0u32..1 << order.len())
            .filter(|set| pinned.is_none_or(|pin| set & (1 << pin) != 0))
            .filter(|set| rises(order, |i| set & (1 << i) != 0))
            .map(|set| set.count_ones() as usize)
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn the_largest_set_in_order_stays_for_every_small_order() {
        for len in 0..=7 {
            for order in orders(len) {
                for pinned in std::iter::once(None).chain((0..len).map(Some)) {
                    let kept = stay(&order, pinned);
                    assert_eq!(kept.len(), len);
                    assert!(rises(&order, |i| kept[i]), "{order:?} {pinned:?} {kept:?}");
                    assert!(pinned.is_none_or(|pin| kept[pin]), "{order:?} {pinned:?}");
                    let size = kept.iter().filter(|kept| **kept).count();
                    assert_eq!(size, best(&order, pinned), "{order:?} {pinned:?}");
                }
            }
        }
    }

    #[test]
    fn old_positions_can_have_gaps() {
        // Items 1 and 3 of the old list left it.
        assert_eq!(stay(&[4, 0, 2], None), [false, true, true]);
        assert_eq!(stay(&[4, 0, 2], Some(0)), [true, false, false]);
    }
}
