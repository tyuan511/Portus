use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    /// Side-by-side split (first = left, second = right; vertical divider).
    Horizontal,
    /// Stacked split (first = top, second = bottom; horizontal divider).
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

pub const MIN_SPLIT_RATIO: f32 = 0.15;
pub const MAX_SPLIT_RATIO: f32 = 0.85;

#[derive(Clone, Debug)]
pub enum PaneNode<T> {
    Leaf {
        id: u64,
        value: T,
    },
    Split {
        id: u64,
        axis: SplitAxis,
        ratio: f32,
        first: Box<PaneNode<T>>,
        second: Box<PaneNode<T>>,
    },
}

#[derive(Clone, Copy, Debug)]
struct NormRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl<T> PaneNode<T> {
    pub fn leaf(id: u64, value: T) -> Self {
        Self::Leaf { id, value }
    }

    pub fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf { .. } => 1,
            Self::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    pub fn first_leaf_id(&self) -> u64 {
        match self {
            Self::Leaf { id, .. } => *id,
            Self::Split { first, .. } => first.first_leaf_id(),
        }
    }

    pub fn find(&self, target_id: u64) -> Option<&T> {
        match self {
            Self::Leaf { id, value } => (*id == target_id).then_some(value),
            Self::Split { first, second, .. } => {
                first.find(target_id).or_else(|| second.find(target_id))
            }
        }
    }

    pub fn for_each_leaf<'a>(&'a self, f: &mut impl FnMut(u64, &'a T)) {
        match self {
            Self::Leaf { id, value } => f(*id, value),
            Self::Split { first, second, .. } => {
                first.for_each_leaf(f);
                second.for_each_leaf(f);
            }
        }
    }

    pub fn leaves(&self) -> Vec<(u64, &T)> {
        let mut out = Vec::new();
        self.for_each_leaf(&mut |id, value| out.push((id, value)));
        out
    }

    pub fn into_leaves(self) -> Vec<T> {
        match self {
            Self::Leaf { value, .. } => vec![value],
            Self::Split { first, second, .. } => {
                let mut out = first.into_leaves();
                out.extend(second.into_leaves());
                out
            }
        }
    }

    pub fn leaf_index(&self, target_id: u64) -> Option<usize> {
        self.leaves().iter().position(|(id, _)| *id == target_id)
    }

    pub fn leaf_id_at(&self, index: usize) -> Option<u64> {
        self.leaves().get(index).map(|(id, _)| *id)
    }

    /// Splits the leaf matching `target_id` in place. Returns `Ok(())` if found.
    pub fn split_at(
        slot: &mut Option<Self>,
        target_id: u64,
        axis: SplitAxis,
        split_id: u64,
        new_leaf_id: u64,
        new_value: T,
    ) -> Result<(), T> {
        let Some(node) = slot.take() else {
            return Err(new_value);
        };
        let (updated, res) = node.split_owned(target_id, axis, split_id, new_leaf_id, new_value);
        *slot = Some(updated);
        res
    }

    fn split_owned(
        self,
        target_id: u64,
        axis: SplitAxis,
        split_id: u64,
        new_leaf_id: u64,
        new_value: T,
    ) -> (Self, Result<(), T>) {
        match self {
            Self::Leaf { id, value } if id == target_id => {
                let split = Self::Split {
                    id: split_id,
                    axis,
                    ratio: 0.5,
                    first: Box::new(Self::Leaf { id, value }),
                    second: Box::new(Self::Leaf {
                        id: new_leaf_id,
                        value: new_value,
                    }),
                };
                (split, Ok(()))
            }
            Self::Leaf { .. } => (self, Err(new_value)),
            Self::Split {
                id,
                axis: node_axis,
                ratio,
                first,
                second,
            } => {
                let (first, res) =
                    first.split_owned(target_id, axis, split_id, new_leaf_id, new_value);
                match res {
                    Ok(()) => (
                        Self::Split {
                            id,
                            axis: node_axis,
                            ratio,
                            first: Box::new(first),
                            second,
                        },
                        Ok(()),
                    ),
                    Err(new_value) => {
                        let (second, res) =
                            second.split_owned(target_id, axis, split_id, new_leaf_id, new_value);
                        (
                            Self::Split {
                                id,
                                axis: node_axis,
                                ratio,
                                first: Box::new(first),
                                second: Box::new(second),
                            },
                            res,
                        )
                    }
                }
            }
        }
    }

    /// Removes the leaf with `target_id`, collapsing its parent `Split` into the
    /// remaining sibling. Returns the removed leaf value and a suggested next
    /// active leaf ID (`None` if the tree is now empty).
    pub fn remove_node(slot: &mut Option<Self>, target_id: u64) -> Option<(T, Option<u64>)> {
        let node = slot.take()?;
        let (remaining, removed) = node.remove_owned(target_id);
        *slot = remaining;
        removed
    }

    fn remove_owned(self, target_id: u64) -> (Option<Self>, Option<(T, Option<u64>)>) {
        match self {
            Self::Leaf { id, value } => {
                if id == target_id {
                    (None, Some((value, None)))
                } else {
                    (Some(Self::Leaf { id, value }), None)
                }
            }
            Self::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => {
                let (first_rem, first_removed) = first.remove_owned(target_id);
                if let Some((removed_val, next_focus)) = first_removed {
                    return match first_rem {
                        Some(first_node) => (
                            Some(Self::Split {
                                id,
                                axis,
                                ratio,
                                first: Box::new(first_node),
                                second,
                            }),
                            Some((removed_val, next_focus)),
                        ),
                        None => {
                            let fallback = second.first_leaf_id();
                            (Some(*second), Some((removed_val, Some(fallback))))
                        }
                    };
                }
                let first_node = first_rem.expect("unremoved child remains");
                let (second_rem, second_removed) = second.remove_owned(target_id);
                if let Some((removed_val, next_focus)) = second_removed {
                    return match second_rem {
                        Some(second_node) => (
                            Some(Self::Split {
                                id,
                                axis,
                                ratio,
                                first: Box::new(first_node),
                                second: Box::new(second_node),
                            }),
                            Some((removed_val, next_focus)),
                        ),
                        None => {
                            let fallback = first_node.last_leaf_id();
                            (Some(first_node), Some((removed_val, Some(fallback))))
                        }
                    };
                }
                let second_node = second_rem.expect("unremoved child remains");
                (
                    Some(Self::Split {
                        id,
                        axis,
                        ratio,
                        first: Box::new(first_node),
                        second: Box::new(second_node),
                    }),
                    None,
                )
            }
        }
    }

    fn last_leaf_id(&self) -> u64 {
        match self {
            Self::Leaf { id, .. } => *id,
            Self::Split { second, .. } => second.last_leaf_id(),
        }
    }

    pub fn set_ratio(&mut self, split_id: u64, ratio: f32) -> bool {
        match self {
            Self::Leaf { .. } => false,
            Self::Split {
                id,
                ratio: current,
                first,
                second,
                ..
            } => {
                if *id == split_id {
                    *current = ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
                    return true;
                }
                first.set_ratio(split_id, ratio) || second.set_ratio(split_id, ratio)
            }
        }
    }

    pub fn equalize(&mut self) {
        if let Self::Split {
            ratio,
            first,
            second,
            ..
        } = self
        {
            *ratio = 0.5;
            first.equalize();
            second.equalize();
        }
    }

    pub fn next_leaf(&self, from_id: u64) -> Option<u64> {
        let leaves = self.leaves();
        if leaves.len() <= 1 {
            return None;
        }
        let pos = leaves.iter().position(|(id, _)| *id == from_id)?;
        Some(leaves[(pos + 1) % leaves.len()].0)
    }

    pub fn prev_leaf(&self, from_id: u64) -> Option<u64> {
        let leaves = self.leaves();
        if leaves.len() <= 1 {
            return None;
        }
        let pos = leaves.iter().position(|(id, _)| *id == from_id)?;
        Some(leaves[(pos + leaves.len() - 1) % leaves.len()].0)
    }

    pub fn navigate(&self, from_id: u64, dir: Direction) -> Option<u64> {
        let mut rects = Vec::new();
        self.collect_rects(
            NormRect {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            &mut rects,
        );
        let (_, src) = rects.iter().find(|(id, _)| *id == from_id).copied()?;
        let src_cx = src.x + src.w * 0.5;
        let src_cy = src.y + src.h * 0.5;

        let pick = |require_overlap: bool| -> Option<u64> {
            let mut best: Option<(f32, f32, u64)> = None;
            for &(cand_id, cand) in &rects {
                if cand_id == from_id {
                    continue;
                }
                let cand_cx = cand.x + cand.w * 0.5;
                let cand_cy = cand.y + cand.h * 0.5;
                let (primary_dist, perp_overlap, perp_dist) = match dir {
                    Direction::Left => {
                        if cand.x + cand.w > src.x + 1e-4 {
                            continue;
                        }
                        let ov = overlap_1d(src.y, src.y + src.h, cand.y, cand.y + cand.h);
                        (src.x - (cand.x + cand.w), ov, (cand_cy - src_cy).abs())
                    }
                    Direction::Right => {
                        if cand.x < src.x + src.w - 1e-4 {
                            continue;
                        }
                        let ov = overlap_1d(src.y, src.y + src.h, cand.y, cand.y + cand.h);
                        (cand.x - (src.x + src.w), ov, (cand_cy - src_cy).abs())
                    }
                    Direction::Up => {
                        if cand.y + cand.h > src.y + 1e-4 {
                            continue;
                        }
                        let ov = overlap_1d(src.x, src.x + src.w, cand.x, cand.x + cand.w);
                        (src.y - (cand.y + cand.h), ov, (cand_cx - src_cx).abs())
                    }
                    Direction::Down => {
                        if cand.y < src.y + src.h - 1e-4 {
                            continue;
                        }
                        let ov = overlap_1d(src.x, src.x + src.w, cand.x, cand.x + cand.w);
                        (cand.y - (src.y + src.h), ov, (cand_cx - src_cx).abs())
                    }
                };
                if require_overlap && perp_overlap <= 1e-4 {
                    continue;
                }
                let score = (primary_dist, perp_dist, cand_id);
                if best.is_none_or(|b| (score.0, score.1) < (b.0, b.1)) {
                    best = Some(score);
                }
            }
            best.map(|(_, _, id)| id)
        };

        pick(true).or_else(|| pick(false))
    }

    fn collect_rects(&self, rect: NormRect, out: &mut Vec<(u64, NormRect)>) {
        match self {
            Self::Leaf { id, .. } => out.push((*id, rect)),
            Self::Split {
                axis: SplitAxis::Horizontal,
                ratio,
                first,
                second,
                ..
            } => {
                let first_w = rect.w * *ratio;
                first.collect_rects(
                    NormRect {
                        x: rect.x,
                        y: rect.y,
                        w: first_w,
                        h: rect.h,
                    },
                    out,
                );
                second.collect_rects(
                    NormRect {
                        x: rect.x + first_w,
                        y: rect.y,
                        w: rect.w - first_w,
                        h: rect.h,
                    },
                    out,
                );
            }
            Self::Split {
                axis: SplitAxis::Vertical,
                ratio,
                first,
                second,
                ..
            } => {
                let first_h = rect.h * *ratio;
                first.collect_rects(
                    NormRect {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: first_h,
                    },
                    out,
                );
                second.collect_rects(
                    NormRect {
                        x: rect.x,
                        y: rect.y + first_h,
                        w: rect.w,
                        h: rect.h - first_h,
                    },
                    out,
                );
            }
        }
    }
}

fn overlap_1d(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::{Direction, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, PaneNode, SplitAxis};

    #[test]
    fn split_navigate_resize_equalize_and_remove_work_on_nested_trees() {
        let mut root = Some(PaneNode::leaf(1, "p1"));
        assert_eq!(root.as_ref().unwrap().leaf_count(), 1);

        // Split horizontally into [1 | 2]
        assert!(PaneNode::split_at(&mut root, 1, SplitAxis::Horizontal, 10, 2, "p2").is_ok());
        // Split pane 2 vertically into [1 | (2 / 3)]
        assert!(PaneNode::split_at(&mut root, 2, SplitAxis::Vertical, 11, 3, "p3").is_ok());

        let tree = root.as_mut().unwrap();
        assert_eq!(tree.leaf_count(), 3);
        assert_eq!(tree.next_leaf(1), Some(2));
        assert_eq!(tree.next_leaf(3), Some(1));
        assert_eq!(tree.prev_leaf(1), Some(3));

        // Geometric navigation
        assert_eq!(tree.navigate(1, Direction::Right), Some(2));
        assert_eq!(tree.navigate(2, Direction::Down), Some(3));
        assert_eq!(tree.navigate(3, Direction::Up), Some(2));
        assert_eq!(tree.navigate(3, Direction::Left), Some(1));
        assert_eq!(tree.navigate(1, Direction::Left), None);

        // Ratio clamp & equalize
        assert!(tree.set_ratio(10, 0.99));
        let PaneNode::Split { ratio, .. } = tree else {
            panic!("expected split");
        };
        assert!((*ratio - MAX_SPLIT_RATIO).abs() < 1e-6);
        assert!(tree.set_ratio(10, 0.01));
        let PaneNode::Split { ratio, .. } = tree else {
            panic!("expected split");
        };
        assert!((*ratio - MIN_SPLIT_RATIO).abs() < 1e-6);
        tree.equalize();
        let PaneNode::Split { ratio, .. } = tree else {
            panic!("expected split");
        };
        assert!((*ratio - 0.5).abs() < 1e-6);

        // Remove leaf 2 -> collapses split 11 into leaf 3
        let (removed, next_focus) = PaneNode::remove_node(&mut root, 2).unwrap();
        assert_eq!(removed, "p2");
        assert_eq!(next_focus, Some(3));
        assert_eq!(root.as_ref().unwrap().leaf_count(), 2);

        // Remove leaf 3 -> collapses split 10 into leaf 1
        let (removed, next_focus) = PaneNode::remove_node(&mut root, 3).unwrap();
        assert_eq!(removed, "p3");
        assert_eq!(next_focus, Some(1));
        assert_eq!(root.as_ref().unwrap().leaf_count(), 1);
    }
}
