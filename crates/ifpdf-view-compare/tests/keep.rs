//! A page packed and read back.

mod made;

use ifpdf_view_compare::Kept;
use made::{Lot, put, tiles};

/// Flat tiles, flat cells and cells of many values, on a page whose last tiles are short and cut a cell.
#[test]
fn what_is_packed_is_read_back() {
    let size = (700, 600);
    let mut lot = Lot(7);
    let mut mixed = vec![40; size.0 * size.1];
    for (n, v) in mixed.iter_mut().enumerate() {
        let (x, y) = (n % size.0, n / size.0);
        // The first tile stays flat, a cell in three of the others has values of its own.
        if (x >= 256 || y >= 256) && (x / 16 + y / 16) % 3 == 0 {
            *v = lot.next() as u8;
        }
    }
    let all: Vec<u8> = (0..size.0 * size.1).map(|_| lot.next() as u8).collect();
    let plates = [mixed, all];
    let mut kept = Kept::new((700, 600), 2, 1 << 30).unwrap();
    // A tile is put with other samples first, as one drawn by half before a stop: the later one counts.
    let [mixed, all] = plates.clone();
    put(&mut kept, &[all, mixed], size, (1, 0));
    for at in tiles(size) {
        put(&mut kept, &plates, size, at);
    }
    for rect in [
        [0, 0, 700, 600],
        [200, 190, 530, 540],
        [255, 255, 257, 257],
        [690, 590, 700, 600],
    ] {
        for (n, plate) in plates.iter().enumerate() {
            let [x0, y0, x1, y1] = rect.map(|v| v as usize);
            let rows = (y0..y1).flat_map(|y| &plate[y * size.0 + x0..y * size.0 + x1]);
            let expected: Vec<u8> = rows.copied().collect();
            assert!(
                kept.read(n, rect).unwrap() == expected,
                "plate {n}, {rect:?}"
            );
        }
    }
    let empty = Kept::new((700, 600), 2, 1 << 30).unwrap();
    assert!(empty.held() < kept.held() && kept.held() <= Kept::most((700, 600), 2).unwrap());
}
