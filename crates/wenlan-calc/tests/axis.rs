use wenlan_calc::axis::AxisIndex;
use wenlan_model::{
    id::AxisRunId,
    sheet::{Axis, AxisRun, AxisSegment, MAX_ROWS},
};
fn run(n: u128) -> AxisRunId {
    AxisRunId::from_u128(n).unwrap()
}
fn init(n: u32) -> AxisIndex {
    AxisIndex::from_model(
        &Axis {
            runs: vec![AxisRun {
                id: run(1),
                length: n,
            }],
            segments: vec![AxisSegment {
                run: run(1),
                first: 0,
                length: n,
                hidden: false,
            }],
        },
        20,
    )
    .unwrap()
}
#[test]
fn million_row_rank_pixel_hidden_and_inverse_use_only_run_fragments() {
    let mut axis = init(MAX_ROWS);
    assert_eq!(axis.segment_count(), 1);
    assert_eq!(axis.pixel_at(MAX_ROWS), Some(20 * u64::from(MAX_ROWS)));
    axis.resize(6, 4, 71).unwrap();
    axis.set_hidden(2, 6, true).unwrap();
    assert_eq!(axis.visible_len(), MAX_ROWS - 6);
    assert_eq!(axis.pixel_at(2), Some(40));
    assert_eq!(axis.pixel_at(8), Some(40));
    assert_eq!(axis.rank_at_pixel(40), Some(8));
    assert_eq!(axis.rank_at_pixel(110), Some(8));
    assert_eq!(axis.rank_at_pixel(111), Some(9));
    let swap = axis.reorder_ranks(6, &[9, 6, 8, 7]).unwrap();
    assert_eq!(axis.rank(run(1), 9), Some(6));
    assert_eq!(axis.id_at(9), Some((run(1), 7)));
    assert_eq!(axis.rank_at_pixel(40), Some(6));
    assert_eq!(axis.rank_at_pixel(axis.pixel_at(MAX_ROWS).unwrap()), None);
    axis.undo(&swap).unwrap();
    axis.redo(&swap).unwrap();
    assert!(axis.reorder_ranks(6, &[6, 6]).is_err());
    assert!(axis.reorder_ranks(6, &[4, 5]).is_err());
    assert!(axis.segment_count() < 15);
    let old = axis.id_at(MAX_ROWS - 1).unwrap();
    let ins = axis.insert(0, 1, run(3)).unwrap();
    assert_eq!(axis.rank(old.0, old.1), None);
    assert_eq!(axis.id_at(0), Some((run(3), 0)));
    axis.undo(&ins).unwrap();
    assert_eq!(axis.rank(old.0, old.1), Some(MAX_ROWS - 1));
    assert!(axis.insert(0, 1, run(3)).is_err());
    axis.redo(&ins).unwrap();
}
#[test]
fn seeded_dense_oracle_checks_every_identity_and_pixel_after_mixed_edits() {
    const N: u32 = 127;
    let mut axis = init(N);
    let mut dense: Vec<_> = (0..N).map(|o| (run(1), o, 20u32, false)).collect();
    let mut random = 0xa13730fe3u64;
    let mut next = || {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        (random >> 32) as u32
    };
    for step in 0..900u32 {
        let count = (next() % 9) + 1;
        let start = next() % (N - count + 1);
        let i = start as usize;
        let n = count as usize;
        let original = dense.clone();
        let change = match next() % 5 {
            0 => {
                let id = run(2 + u128::from(step));
                dense.truncate((N - count) as usize);
                dense.splice(i..i, (0..count).map(|o| (id, o, 20, false)));
                axis.insert(start, count, id)
            }
            1 => {
                let id = run(2 + u128::from(step));
                dense.drain(i..i + n);
                dense.extend((0..count).map(|o| (id, o, 20, false)));
                axis.delete(start, count, id)
            }
            2 => {
                let hide = next() % 2 == 1;
                for v in &mut dense[i..i + n] {
                    v.3 = hide;
                }
                axis.set_hidden(start, count, hide)
            }
            3 => {
                let px = next() % 40 + 1;
                for v in &mut dense[i..i + n] {
                    v.2 = px;
                }
                axis.resize(start, count, px)
            }
            _ => {
                let mut order: Vec<_> = (start..start + count).collect();
                for k in 1..order.len() {
                    let j = next() as usize % (k + 1);
                    order.swap(k, j);
                }
                for (j, &rank) in order.iter().enumerate() {
                    dense[i + j] = original[rank as usize];
                }
                axis.reorder_ranks(start, &order)
            }
        }
        .unwrap();
        if step % 7 == 0 {
            axis.undo(&change).unwrap();
            for (k, v) in original.iter().enumerate() {
                assert_eq!(axis.id_at(k as u32), Some((v.0, v.1)));
            }
            axis.redo(&change).unwrap();
        }
        let mut pixel = 0u64;
        let mut visible = 0;
        for (rank, &(id, off, width, hidden)) in dense.iter().enumerate() {
            let rank = rank as u32;
            assert_eq!(axis.id_at(rank), Some((id, off)));
            assert_eq!(axis.rank(id, off), Some(rank));
            assert_eq!(axis.pixel_at(rank), Some(pixel));
            if !hidden {
                assert_eq!(axis.rank_at_pixel(pixel), Some(rank));
                pixel += u64::from(width);
                assert_eq!(axis.rank_at_pixel(pixel - 1), Some(rank));
                visible += 1;
            }
        }
        assert_eq!(axis.visible_len(), visible);
        assert_eq!(axis.pixel_at(N), Some(pixel));
        assert_eq!(axis.rank_at_pixel(pixel), None);
    }
}

#[test]
fn highly_fragmented_adversarial_order_keeps_logarithmic_lookup_depth() {
    let mut axis = init(MAX_ROWS);
    for i in 0..4096 {
        axis.set_hidden(i, 1, false).unwrap();
    }
    assert_eq!(axis.segment_count(), 1);
    for i in 0..4096 {
        axis.resize(i * 2, 1, 9).unwrap();
    }
    let reverse: Vec<_> = (0..8192).rev().collect();
    axis.reorder_ranks(0, &reverse).unwrap();
    assert!(axis.segment_count() >= 8192);
    // AVL height < 1.45 log2(S+2), independent of ordered insertions.
    assert!(f64::from(axis.tree_height()) < 1.45 * ((axis.segment_count() + 2) as f64).log2());
    for rank in 0..8192 {
        let off = 8191 - rank;
        assert_eq!(axis.id_at(rank), Some((run(1), off)));
        assert_eq!(axis.rank(run(1), off), Some(rank));
        let px = axis.pixel_at(rank).unwrap();
        assert_eq!(axis.rank_at_pixel(px), Some(rank));
    }
}
