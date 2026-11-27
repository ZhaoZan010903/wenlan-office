use std::{env, fs::File};
use wenlan_calc::{Scalar, pivot::Summary};
use wenlan_ooxml::{
    opc::{Limits, Package},
    xlsx::Spreadsheet,
};

/// The first path points to the native Excel-authored chart/pivot/slicer specimen.
/// The second is Excel's Save As output after setting D2 to 30, editing the first
/// series name, refreshing, and clearing the report's slicer on the WenLan export.
#[test]
#[ignore = "requires the two workbooks from the installed Excel interoperability run"]
fn read_excel_authored_and_excel_resaved_native_objects() {
    for (var, edited) in [
        ("WENLAN_TEST_EXCEL_NATIVE_OBJECTS", false),
        ("WENLAN_TEST_EXCEL_RESAVED_OBJECTS", true),
    ] {
        let mut pkg = Package::open(
            File::open(env::var_os(var).expect(var)).unwrap(),
            Limits::default(),
        )
        .unwrap();
        let b = Spreadsheet::read(&mut pkg).unwrap();
        assert!(
            b.objects.unsupported.is_empty(),
            "{:?}",
            b.objects.unsupported
        );
        assert_eq!(b.objects.charts.len(), 1);
        let chart = &b.objects.charts[0];
        let pivot = &b.objects.pivots[0];
        assert_eq!(pivot.definition.row_fields, [0, 1]);
        assert_eq!(pivot.definition.column_field, Some(2));
        assert_eq!(pivot.definition.summary, Summary::Average);
        assert_eq!(pivot.slicer_views.len(), 1);
        assert_eq!(pivot.definition.slicers[0].selected, None);
        assert_eq!(pivot.slicer_views[0].caption, "类别");
        assert_eq!(pivot.cached_records, 4);
        let s = b.sheets.iter().find(|s| s.id == pivot.sheet).unwrap();
        assert_eq!(
            s.cell("D8").unwrap().unwrap().value,
            Scalar::Number(if edited { 37.0 } else { 32.0 })
        );
        if edited {
            assert_eq!(chart.series[0].title, "Edited series");
            assert_eq!(chart.series.len(), 4)
        } else {
            assert_eq!(chart.series.len(), 1);
            assert_eq!(chart.series[0].values[&0], 10.)
        }
    }
}
