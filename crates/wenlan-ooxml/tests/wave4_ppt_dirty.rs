use std::{
    fs,
    io::{self, Cursor},
    path::Path,
};
use wenlan_ooxml::{
    opc::{Limits, Package, Parts},
    pptx::*,
};

const P_NS: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const C_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const CHART_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
const IMG_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const CHART_MIME: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";

/// Genuine CRC-verified 4x4 slate-violet PNG (125 bytes, RGBA8).
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x08, 0x06, 0x00, 0x00, 0x00, 0xA9, 0xF1, 0x9E,
    0x7E, 0x00, 0x00, 0x00, 0x01, 0x73, 0x52, 0x47, 0x42, 0x00, 0xAE, 0xCE, 0x1C, 0xE9, 0x00, 0x00,
    0x00, 0x04, 0x67, 0x41, 0x4D, 0x41, 0x00, 0x00, 0xB1, 0x8F, 0x0B, 0xFC, 0x61, 0x05, 0x00, 0x00,
    0x00, 0x09, 0x70, 0x48, 0x59, 0x73, 0x00, 0x00, 0x0E, 0xC3, 0x00, 0x00, 0x0E, 0xC3, 0x01, 0xC7,
    0x6F, 0xA8, 0x64, 0x00, 0x00, 0x00, 0x12, 0x49, 0x44, 0x41, 0x54, 0x18, 0x57, 0x63, 0x28, 0xCA,
    0xD9, 0xFB, 0x1F, 0x19, 0x33, 0x90, 0x2E, 0x00, 0x00, 0x78, 0x0F, 0x29, 0xA1, 0xC3, 0xC7, 0xA2,
    0x48, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn build_dirty_commercial_deck() -> io::Result<Vec<u8>> {
    let deck = DeckBuilder::from_outline(
        "商业路演封面",
        "# 商业路演封面\n副标题\n## 第二页图表与图片填充\n概要",
    );
    let mut base_bytes = Vec::new();
    deck.write(&mut base_bytes)?;

    let mut pkg = Package::open(Cursor::new(&base_bytes), Limits::default())?;
    let mut parts = Parts::new();

    // Custom enterprise theme with vivid known slots
    let theme_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="{A_NS}" name="Wave4DirtyTheme">
  <a:themeElements>
    <a:clrScheme name="Wave4Dirty">
      <a:dk1><a:srgbClr val="0F172A"/></a:dk1>
      <a:lt1><a:srgbClr val="FFFFFF"/></a:lt1>
      <a:dk2><a:srgbClr val="334155"/></a:dk2>
      <a:lt2><a:srgbClr val="F1F5F9"/></a:lt2>
      <a:accent1><a:srgbClr val="1E40AF"/></a:accent1>
      <a:accent2><a:srgbClr val="10B981"/></a:accent2>
      <a:accent3><a:srgbClr val="B54A2E"/></a:accent3>
      <a:accent4><a:srgbClr val="7C3AED"/></a:accent4>
      <a:accent5><a:srgbClr val="D97706"/></a:accent5>
      <a:accent6><a:srgbClr val="0D9488"/></a:accent6>
      <a:hlink><a:srgbClr val="2563EB"/></a:hlink>
      <a:folHlink><a:srgbClr val="6D28D9"/></a:folHlink>
    </a:clrScheme>
    <a:fontScheme name="Office">
      <a:majorFont><a:latin typeface="Microsoft YaHei"/><a:ea typeface="Microsoft YaHei"/><a:cs typeface=""/></a:majorFont>
      <a:minorFont><a:latin typeface="Microsoft YaHei"/><a:ea typeface="Microsoft YaHei"/><a:cs typeface=""/></a:minorFont>
    </a:fontScheme>
    <a:fmtScheme name="Office">
      <a:fillStyleLst>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
      </a:fillStyleLst>
      <a:lnStyleLst>
        <a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln>
        <a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln>
        <a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln>
      </a:lnStyleLst>
      <a:effectStyleLst>
        <a:effectStyle><a:effectLst/></a:effectStyle>
        <a:effectStyle><a:effectLst/></a:effectStyle>
        <a:effectStyle><a:effectLst/></a:effectStyle>
      </a:effectStyleLst>
      <a:bgFillStyleLst>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
      </a:bgFillStyleLst>
    </a:fmtScheme>
  </a:themeElements>
</a:theme>"#
    );
    parts.put("ppt/theme/theme1.xml", theme_xml.into_bytes())?;

    // Slide 1: clrMapOvr + gradient background + <p:style> tint/alpha/prstClr + nested grpSp with chOff/chExt/flipH/grpFill
    // + cxnSp with dashed style + tailEnd + custGeom bezier + embedded Column chart + lumMod/lumOff table
    let slide1_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="{A_NS}" xmlns:r="{R_NS}" xmlns:p="{P_NS}" xmlns:c="{C_NS}">
  <p:cSld>
    <p:bg>
      <p:bgPr>
        <a:gradFill>
          <a:gsLst>
            <a:gs pos="0"><a:srgbClr val="0F172A"/></a:gs>
            <a:gs pos="100000"><a:schemeClr val="accent1"><a:lumMod val="65000"/></a:schemeClr></a:gs>
          </a:gsLst>
          <a:lin ang="5400000" scaled="1"/>
        </a:gradFill>
        <a:effectLst/>
      </p:bgPr>
    </p:bg>
    <p:spTree>
      <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
      <p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>

      <p:sp>
        <p:nvSpPr><p:cNvPr id="10" name="StyledCard"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr>
          <a:xfrm><a:off x="457200" y="381000"/><a:ext cx="3657600" cy="1143000"/></a:xfrm>
          <a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val 20000"/></a:avLst></a:prstGeom>
        </p:spPr>
        <p:style>
          <a:lnRef idx="1"><a:prstClr val="crimson"/></a:lnRef>
          <a:fillRef idx="1"><a:schemeClr val="accent2"><a:tint val="70000"/><a:alpha val="80000"/></a:schemeClr></a:fillRef>
          <a:effectRef idx="0"><a:srgbClr val="000000"/></a:effectRef>
          <a:fontRef idx="minor"><a:srgbClr val="FFFFFF"/></a:fontRef>
        </p:style>
        <p:txBody>
          <a:bodyPr anchor="ctr" lIns="127000" tIns="63500" rIns="127000" bIns="63500"/>
          <a:lstStyle/>
          <a:p><a:pPr algn="ctr"/><a:r><a:rPr lang="zh-CN" sz="2400" b="1"/><a:t>2026 年度经营亮点</a:t></a:r></a:p>
        </p:txBody>
      </p:sp>

      <p:grpSp>
        <p:nvGrpSpPr><p:cNvPr id="20" name="OuterGroup"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
        <p:grpSpPr>
          <a:xfrm flipH="1">
            <a:off x="1000000" y="2000000"/>
            <a:ext cx="4000000" cy="2000000"/>
            <a:chOff x="1000" y="1000"/>
            <a:chExt cx="2000" cy="1000"/>
          </a:xfrm>
          <a:solidFill><a:srgbClr val="224466"/></a:solidFill>
        </p:grpSpPr>
        <p:grpSp>
          <p:nvGrpSpPr><p:cNvPr id="21" name="InnerGroup"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
          <p:grpSpPr>
            <a:xfrm>
              <a:off x="1200" y="1100"/>
              <a:ext cx="800" cy="500"/>
              <a:chOff x="0" y="0"/>
              <a:chExt cx="400" cy="250"/>
            </a:xfrm>
          </p:grpSpPr>
          <p:sp>
            <p:nvSpPr><p:cNvPr id="22" name="NestedBadge"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
            <p:spPr>
              <a:xfrm><a:off x="100" y="50"/><a:ext cx="200" cy="100"/></a:xfrm>
              <a:prstGeom prst="chevron"><a:avLst/></a:prstGeom>
              <a:grpFill/>
            </p:spPr>
            <p:txBody>
              <a:bodyPr anchor="ctr"/>
              <a:lstStyle/>
              <a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="1400"/><a:t>组内继承徽章</a:t></a:r></a:p>
            </p:txBody>
          </p:sp>
        </p:grpSp>
      </p:grpSp>

      <p:cxnSp>
        <p:nvCxnSpPr><p:cNvPr id="30" name="FlowConnector"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr>
        <p:spPr>
          <a:xfrm><a:off x="4300000" y="950000"/><a:ext cx="1400000" cy="600000"/></a:xfrm>
          <a:prstGeom prst="bentConnector3"><a:avLst/></a:prstGeom>
          <a:ln w="25400"><a:prstDash val="dash"/><a:tailEnd type="triangle"/></a:ln>
        </p:spPr>
        <p:style>
          <a:lnRef idx="1"><a:schemeClr val="accent2"/></a:lnRef>
          <a:fillRef idx="0"><a:srgbClr val="000000"/></a:fillRef>
          <a:effectRef idx="0"><a:srgbClr val="000000"/></a:effectRef>
          <a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef>
        </p:style>
      </p:cxnSp>

      <p:sp>
        <p:nvSpPr><p:cNvPr id="40" name="CustomRibbon"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr>
          <a:xfrm><a:off x="457200" y="4200000"/><a:ext cx="2400000" cy="1400000"/></a:xfrm>
          <a:custGeom>
            <a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="l" t="t" r="r" b="b"/>
            <a:pathLst>
              <a:path w="1000" h="1000">
                <a:moveTo><a:pt x="0" y="200"/></a:moveTo>
                <a:lnTo><a:pt x="800" y="200"/></a:lnTo>
                <a:quadBezTo><a:pt x="1000" y="500"/><a:pt x="800" y="800"/></a:quadBezTo>
                <a:cubicBezTo><a:pt x="500" y="950"/><a:pt x="200" y="750"/><a:pt x="0" y="800"/></a:cubicBezTo>
                <a:close/>
              </a:path>
            </a:pathLst>
          </a:custGeom>
          <a:solidFill><a:schemeClr val="accent2"><a:shade val="60000"/></a:schemeClr></a:solidFill>
        </p:spPr>
        <p:txBody>
          <a:bodyPr anchor="ctr"/>
          <a:lstStyle/>
          <a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="1600"/><a:t>矢量盾徽</a:t></a:r></a:p>
        </p:txBody>
      </p:sp>

      <p:graphicFrame>
        <p:nvGraphicFramePr><p:cNvPr id="50" name="RevenueChart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
        <p:xfrm><a:off x="6000000" y="450000"/><a:ext cx="5600000" cy="3600000"/></p:xfrm>
        <a:graphic>
          <a:graphicData uri="{C_NS}">
            <c:chart r:id="rIdChart1"/>
          </a:graphicData>
        </a:graphic>
      </p:graphicFrame>

      <p:graphicFrame>
        <p:nvGraphicFramePr><p:cNvPr id="60" name="KpiTable"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
        <p:xfrm><a:off x="6000000" y="4300000"/><a:ext cx="5600000" cy="1800000"/></p:xfrm>
        <a:graphic>
          <a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">
            <a:tbl>
              <a:tblGrid><a:gridCol w="2800000"/><a:gridCol w="2800000"/></a:tblGrid>
              <a:tr h="900000">
                <a:tc>
                  <a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr algn="ctr"/><a:r><a:rPr b="1"/><a:t>指标</a:t></a:r></a:p></a:txBody>
                  <a:tcPr><a:solidFill><a:schemeClr val="accent1"><a:lumMod val="60000"/><a:lumOff val="40000"/></a:schemeClr></a:solidFill></a:tcPr>
                </a:tc>
                <a:tc>
                  <a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr algn="r"/><a:r><a:rPr b="1"/><a:t>完成率</a:t></a:r></a:p></a:txBody>
                  <a:tcPr><a:solidFill><a:srgbClr val="1E40AF"/></a:solidFill></a:tcPr>
                </a:tc>
              </a:tr>
              <a:tr h="900000">
                <a:tc>
                  <a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>华东大区</a:t></a:r></a:p></a:txBody>
                  <a:tcPr><a:solidFill><a:srgbClr val="F8FAFC"/></a:solidFill></a:tcPr>
                </a:tc>
                <a:tc>
                  <a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr algn="r"/><a:r><a:t>118.4%</a:t></a:r></a:p></a:txBody>
                  <a:tcPr><a:solidFill><a:srgbClr val="F8FAFC"/></a:solidFill></a:tcPr>
                </a:tc>
              </a:tr>
            </a:tbl>
          </a:graphicData>
        </a:graphic>
      </p:graphicFrame>
    </p:spTree>
  </p:cSld>
  <p:clrMapOvr>
    <a:overrideClrMapping bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent3" accent2="accent2" accent3="accent1" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>
  </p:clrMapOvr>
</p:sld>"#
    );
    parts.put("ppt/slides/slide1.xml", slide1_xml.into_bytes())?;

    let chart1_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="{C_NS}" xmlns:a="{A_NS}" xmlns:r="{R_NS}">
  <c:date1904 val="0"/>
  <c:roundedCorners val="0"/>
  <c:chart>
    <c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>年度营收对比</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>
    <c:autoTitleDeleted val="0"/>
    <c:plotArea>
      <c:layout/>
      <c:barChart>
        <c:barDir val="col"/>
        <c:grouping val="clustered"/>
        <c:varyColors val="0"/>
        <c:ser>
          <c:idx val="0"/><c:order val="0"/>
          <c:tx><c:v>实际营收</c:v></c:tx>
          <c:spPr><a:solidFill><a:srgbClr val="3B82F6"/></a:solidFill></c:spPr>
          <c:cat><c:strLit>
            <c:ptCount val="4"/>
            <c:pt idx="0"><c:v>Q1</c:v></c:pt>
            <c:pt idx="1"><c:v>Q2</c:v></c:pt>
            <c:pt idx="2"><c:v>Q3</c:v></c:pt>
            <c:pt idx="3"><c:v>Q4</c:v></c:pt>
          </c:strLit></c:cat>
          <c:val><c:numLit>
            <c:formatCode>General</c:formatCode>
            <c:ptCount val="4"/>
            <c:pt idx="0"><c:v>120</c:v></c:pt>
            <c:pt idx="1"><c:v>165</c:v></c:pt>
            <c:pt idx="2"><c:v>210</c:v></c:pt>
            <c:pt idx="3"><c:v>285</c:v></c:pt>
          </c:numLit></c:val>
        </c:ser>
        <c:ser>
          <c:idx val="1"/><c:order val="1"/>
          <c:tx><c:v>目标营收</c:v></c:tx>
          <c:cat><c:strLit>
            <c:ptCount val="4"/>
            <c:pt idx="0"><c:v>Q1</c:v></c:pt>
            <c:pt idx="1"><c:v>Q2</c:v></c:pt>
            <c:pt idx="2"><c:v>Q3</c:v></c:pt>
            <c:pt idx="3"><c:v>Q4</c:v></c:pt>
          </c:strLit></c:cat>
          <c:val><c:numLit>
            <c:formatCode>General</c:formatCode>
            <c:ptCount val="4"/>
            <c:pt idx="0"><c:v>110</c:v></c:pt>
            <c:pt idx="1"><c:v>150</c:v></c:pt>
            <c:pt idx="2"><c:v>200</c:v></c:pt>
            <c:pt idx="3"><c:v>250</c:v></c:pt>
          </c:numLit></c:val>
        </c:ser>
        <c:axId val="1001"/>
        <c:axId val="1002"/>
      </c:barChart>
      <c:catAx>
        <c:axId val="1001"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:tickLblPos val="nextTo"/><c:crossAx val="1002"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/>
      </c:catAx>
      <c:valAx>
        <c:axId val="1002"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines/><c:tickLblPos val="nextTo"/><c:crossAx val="1001"/><c:crosses val="autoZero"/><c:crossBetween val="between"/>
      </c:valAx>
    </c:plotArea>
    <c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>
    <c:plotVisOnly val="1"/>
  </c:chart>
</c:chartSpace>"#
    );
    parts.put("ppt/charts/chart1.xml", chart1_xml.into_bytes())?;
    parts.content_type("ppt/charts/chart1.xml", CHART_MIME)?;
    parts.rel(
        "ppt/slides/slide1.xml",
        "rIdChart1",
        CHART_REL,
        "ppt/charts/chart1.xml",
    )?;

    // Slide 2: Picture background (blipFill) + shape blipFill + horizontal line <p:sp> (cy=0) + Pie chart
    let slide2_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="{A_NS}" xmlns:r="{R_NS}" xmlns:p="{P_NS}" xmlns:c="{C_NS}">
  <p:cSld>
    <p:bg>
      <p:bgPr>
        <a:blipFill><a:blip r:embed="rIdBgImg"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>
        <a:effectLst/>
      </p:bgPr>
    </p:bg>
    <p:spTree>
      <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
      <p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>
      <p:sp>
        <p:nvSpPr><p:cNvPr id="70" name="HexPhoto"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr>
          <a:xfrm><a:off x="600000" y="800000"/><a:ext cx="3000000" cy="2400000"/></a:xfrm>
          <a:prstGeom prst="hexagon"><a:avLst/></a:prstGeom>
          <a:blipFill><a:blip r:embed="rIdBgImg"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>
          <a:ln w="19050"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></a:ln>
        </p:spPr>
      </p:sp>
      <p:sp>
        <p:nvSpPr><p:cNvPr id="71" name="TitleRule"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr>
          <a:xfrm><a:off x="600000" y="500000"/><a:ext cx="8000000" cy="0"/></a:xfrm>
          <a:prstGeom prst="line"><a:avLst/></a:prstGeom>
          <a:ln w="19050"><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:prstDash val="dot"/></a:ln>
        </p:spPr>
      </p:sp>
      <p:graphicFrame>
        <p:nvGraphicFramePr><p:cNvPr id="72" name="SharePie"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
        <p:xfrm><a:off x="4600000" y="900000"/><a:ext cx="6200000" cy="4500000"/></p:xfrm>
        <a:graphic>
          <a:graphicData uri="{C_NS}">
            <c:chart r:id="rIdChart2"/>
          </a:graphicData>
        </a:graphic>
      </p:graphicFrame>
    </p:spTree>
  </p:cSld>
</p:sld>"#
    );
    parts.put("ppt/slides/slide2.xml", slide2_xml.into_bytes())?;
    parts.put("ppt/media/bg_dirty.png", PNG_1X1.to_vec())?;
    parts.content_type("ppt/media/bg_dirty.png", "image/png")?;
    parts.rel(
        "ppt/slides/slide2.xml",
        "rIdBgImg",
        IMG_REL,
        "ppt/media/bg_dirty.png",
    )?;

    let chart2_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="{C_NS}" xmlns:a="{A_NS}" xmlns:r="{R_NS}">
  <c:date1904 val="0"/>
  <c:roundedCorners val="0"/>
  <c:chart>
    <c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>渠道占比</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title>
    <c:autoTitleDeleted val="0"/>
    <c:plotArea>
      <c:layout/>
      <c:pieChart>
        <c:varyColors val="1"/>
        <c:ser>
          <c:idx val="0"/><c:order val="0"/>
          <c:tx><c:v>占比</c:v></c:tx>
          <c:cat><c:strLit>
            <c:ptCount val="3"/>
            <c:pt idx="0"><c:v>直销</c:v></c:pt>
            <c:pt idx="1"><c:v>渠道</c:v></c:pt>
            <c:pt idx="2"><c:v>线上</c:v></c:pt>
          </c:strLit></c:cat>
          <c:val><c:numLit>
            <c:formatCode>General</c:formatCode>
            <c:ptCount val="3"/>
            <c:pt idx="0"><c:v>48</c:v></c:pt>
            <c:pt idx="1"><c:v>32</c:v></c:pt>
            <c:pt idx="2"><c:v>20</c:v></c:pt>
          </c:numLit></c:val>
        </c:ser>
        <c:firstSliceAng val="0"/>
      </c:pieChart>
    </c:plotArea>
    <c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>
    <c:plotVisOnly val="1"/>
  </c:chart>
</c:chartSpace>"#
    );
    parts.put("ppt/charts/chart2.xml", chart2_xml.into_bytes())?;
    parts.content_type("ppt/charts/chart2.xml", CHART_MIME)?;
    parts.rel(
        "ppt/slides/slide2.xml",
        "rIdChart2",
        CHART_REL,
        "ppt/charts/chart2.xml",
    )?;

    let mut out = Vec::new();
    pkg.rewrite(parts, &mut out)?;
    Ok(out)
}

#[test]
fn dirty_commercial_deck_colors_gradients_styles_groups_connectors_custom_and_charts()
-> io::Result<()> {
    let bytes = build_dirty_commercial_deck()?;
    if let Ok(path) = std::env::var("WENLAN_WAVE4_DIRTY_PPTX")
        && !path.trim().is_empty()
    {
        if let Some(parent) = Path::new(&path).parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &bytes)?;
    }

    let mut pres = Presentation::open(Cursor::new(&bytes), Limits::default())?;
    let slides = pres.slides().to_vec();
    assert_eq!(slides.len(), 2);

    // --- Slide 1 checks ---
    let s1 = pres.resolved_visual_slide(slides[0].id)?;

    // 1. Gradient background with clrMapOvr (accent1 -> accent3 = #B54A2E) + lumMod 65%
    match &s1.background {
        PaintFill::LinearGradient { angle_deg, stops } => {
            assert!((angle_deg - 90.0).abs() < 1e-3);
            assert_eq!(stops.len(), 2);
            assert_eq!(stops[0].1, [0x0F, 0x17, 0x2A, 255]);
            // Base #B54A2E is warm terracotta (R > B); after lumMod 65% R must still dominate B!
            let c1 = stops[1].1;
            assert!(
                c1[0] > c1[2] + 40,
                "expected overridden terracotta accent3 darkened by lumMod, got {c1:?}"
            );
            assert!(c1[0] < 0xB5, "lumMod 65% should darken #B54A2E, got {c1:?}");
        }
        other => panic!("expected LinearGradient slide background, got {other:?}"),
    }

    // 2. <p:style> fillRef (accent2 + tint 70% + alpha 80%), lnRef (prstClr crimson), fontRef (#FFFFFF),
    //    bodyPr anchor="ctr", adjust=0.20, centered text
    let card = s1
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(10))
        .expect("StyledCard");
    assert_eq!(card.text_anchor, TextAnchorV::Middle);
    assert!((card.text_insets.left_pt - 10.0).abs() < 0.05);
    assert_eq!(card.default_text_color, Some([255, 255, 255, 255]));
    assert_eq!(card.paragraphs[0].align.as_deref(), Some("ctr"));
    match &card.kind {
        SlideGraphicKind::Shape { preset, adjust, .. } => {
            assert_eq!(preset, "roundRect");
            assert!((adjust.unwrap() - 0.2).abs() < 1e-4);
        }
        other => panic!("expected roundRect shape, got {other:?}"),
    }
    match card.fill {
        PaintFill::Solid(rgba) => {
            // accent2 = #10B981 (16, 185, 129), tint 70%: c' = c*0.7 + 255*0.3 -> (88, 206, 167), alpha=204
            assert!((i16::from(rgba[0]) - 88).abs() <= 2, "got {rgba:?}");
            assert!((i16::from(rgba[1]) - 206).abs() <= 2, "got {rgba:?}");
            assert!((i16::from(rgba[2]) - 167).abs() <= 2, "got {rgba:?}");
            assert!((i16::from(rgba[3]) - 204).abs() <= 1, "got {rgba:?}");
        }
        ref other => panic!("expected tinted Solid fill, got {other:?}"),
    }
    let card_stroke = card.stroke.expect("crimson lnRef stroke");
    assert_eq!(card_stroke.color, [220, 20, 60, 255]);

    // 3. Recursive 2-level p:grpSp with chOff/chExt scaling + flipH + <a:grpFill/>
    let nested = s1
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(22))
        .expect("NestedBadge inside 2-level group");
    // Math verification:
    // Outer group: world (1_000_000, 2_000_000, cx=4_000_000, cy=2_000_000), chOff=(1000,1000), chExt=(2000,1000) -> scale=(2000, 2000), flipH=true
    // Inner group raw: (1200, 1100, cx=800, cy=500):
    //   unflipped local_x = (1200 - 1000)*2000 = 400_000, w = 800*2000 = 1_600_000
    //   flipped local_x = 4_000_000 - 400_000 - 1_600_000 = 2_000_000 -> world x = 3_000_000
    //   local_y = (1100 - 1000)*2000 = 200_000 -> world y = 2_200_000, h = 1_000_000
    //   Inner chOff=(0,0), chExt=(400,250) -> inner scale=(4000, 4000), inherits flipH=true
    // Badge raw: (100, 50, cx=200, cy=100):
    //   unflipped local_x = 100*4000 = 400_000, w = 200*4000 = 800_000
    //   flipped inside inner (width 1_600_000): local_x = 1_600_000 - 400_000 - 800_000 = 400_000 -> world x = 3_400_000
    //   local_y = 50*4000 = 200_000 -> world y = 2_400_000, h = 400_000
    assert_eq!(nested.geometry.x, 3_400_000);
    assert_eq!(nested.geometry.y, 2_400_000);
    assert_eq!(nested.geometry.cx, 800_000);
    assert_eq!(nested.geometry.cy, 400_000);
    assert!(nested.flip_h);
    assert!(!nested.flip_v);
    assert_eq!(nested.fill, PaintFill::Solid([0x22, 0x44, 0x66, 255]));

    // 4. Connector p:cxnSp inheriting color from <p:style><a:lnRef> while preserving w/dash/tailEnd
    let conn = s1
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(30))
        .expect("FlowConnector");
    assert_eq!(
        conn.kind,
        SlideGraphicKind::Connector {
            preset: "bentConnector3".into()
        }
    );
    let conn_stroke = conn.stroke.expect("connector stroke");
    assert_eq!(conn_stroke.color, [0x10, 0xB9, 0x81, 255]);
    assert!((conn_stroke.width_pt - 2.0).abs() < 1e-3);
    assert_eq!(conn_stroke.dash, DashStyle::Dash);
    assert!(!conn_stroke.head_arrow);
    assert!(conn_stroke.tail_arrow);

    // 5. Custom geometry a:custGeom + shade color transform
    let ribbon = s1
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(40))
        .expect("CustomRibbon");
    match &ribbon.kind {
        SlideGraphicKind::Shape {
            custom: Some(cg), ..
        } => {
            assert_eq!(cg.width, 1000.0);
            assert_eq!(cg.height, 1000.0);
            assert_eq!(cg.commands.len(), 5);
            assert!(matches!(cg.commands[0], CustomPathCmd::MoveTo(0.0, 200.0)));
            assert!(matches!(cg.commands[2], CustomPathCmd::QuadTo(..)));
            assert!(matches!(cg.commands[3], CustomPathCmd::CubicTo(..)));
            assert!(matches!(cg.commands[4], CustomPathCmd::Close));
        }
        other => panic!("expected CustomGeometry shape, got {other:?}"),
    }
    match ribbon.fill {
        PaintFill::Solid(rgba) => {
            // accent2 (16, 185, 129) * 0.6 = (10, 111, 77)
            assert!((i16::from(rgba[0]) - 10).abs() <= 1, "got {rgba:?}");
            assert!((i16::from(rgba[1]) - 111).abs() <= 1, "got {rgba:?}");
            assert!((i16::from(rgba[2]) - 77).abs() <= 1, "got {rgba:?}");
        }
        ref other => panic!("expected shaded Solid fill, got {other:?}"),
    }

    // 6. Embedded Column Chart (c:chart -> ppt/charts/chart1.xml)
    let chart_obj = s1
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(50))
        .expect("RevenueChart");
    match &chart_obj.kind {
        SlideGraphicKind::Chart(chart) => {
            assert_eq!(chart.title, "年度营收对比");
            assert_eq!(chart.kind, SlideChartKind::Column);
            assert_eq!(chart.series.len(), 2);
            assert_eq!(chart.series[0].name, "实际营收");
            assert_eq!(chart.series[0].color, Some([0x3B, 0x82, 0xF6, 255]));
            assert_eq!(chart.series[0].categories, vec!["Q1", "Q2", "Q3", "Q4"]);
            assert_eq!(chart.series[0].values, vec![120.0, 165.0, 210.0, 285.0]);
            // Series 2 falls back to accent2 (#10B981)
            assert_eq!(chart.series[1].color, Some([0x10, 0xB9, 0x81, 255]));
        }
        other => panic!("expected Chart graphic, got {other:?}"),
    }

    // 7. Table header cell resolved with clrMapOvr + lumMod/lumOff (NOT raw #B54A2E or #1E40AF)
    let tables = pres.slide_tables(slides[0].id)?;
    assert_eq!(tables.len(), 1);
    let hdr_fill = tables[0].rows[0][0].fill.as_deref().expect("header fill");
    assert_ne!(hdr_fill, "B54A2E", "lumMod+lumOff must lighten accent3");
    assert_ne!(hdr_fill, "1E40AF", "clrMapOvr must override accent1");
    // Ensure table ObjectId(60) was NOT duplicated into visual.graphics
    assert!(!s1.graphics.iter().any(|g| g.id == ObjectId(60)));

    // --- Slide 2 checks ---
    let s2 = pres.resolved_visual_slide(slides[1].id)?;
    assert!(matches!(
        s2.background,
        PaintFill::Picture { ref relationship, .. } if relationship == "rIdBgImg"
    ));
    let hex_photo = s2
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(70))
        .expect("HexPhoto");
    assert!(matches!(
        hex_photo.fill,
        PaintFill::Picture { ref relationship, .. } if relationship == "rIdBgImg"
    ));
    let rule = s2
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(71))
        .expect("TitleRule zero-height line");
    assert!(matches!(rule.kind, SlideGraphicKind::Connector { .. }));
    assert_eq!(rule.stroke.unwrap().dash, DashStyle::Dot);

    let pie_obj = s2
        .graphics
        .iter()
        .find(|g| g.id == ObjectId(72))
        .expect("SharePie");
    match &pie_obj.kind {
        SlideGraphicKind::Chart(chart) => {
            assert_eq!(chart.title, "渠道占比");
            assert_eq!(chart.kind, SlideChartKind::Pie);
            assert_eq!(chart.series[0].values, vec![48.0, 32.0, 20.0]);
        }
        other => panic!("expected Pie chart, got {other:?}"),
    }

    Ok(())
}

#[test]
fn deeply_nested_groups_respect_depth_limit_without_overflow() -> io::Result<()> {
    let deck = DeckBuilder::from_outline("Depth", "# Root\nBody");
    let mut base_bytes = Vec::new();
    deck.write(&mut base_bytes)?;
    let mut pkg = Package::open(Cursor::new(&base_bytes), Limits::default())?;

    let mut nested = String::new();
    for i in 0..24 {
        nested.push_str(&format!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="{}" name="G{i}"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
            <p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="1000000" cy="1000000"/></a:xfrm></p:grpSpPr>"#,
            100 + i
        ));
    }
    nested.push_str(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="999" name="TooDeep"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="500000" cy="500000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:sp>"#,
    );
    for _ in 0..24 {
        nested.push_str("</p:grpSp>");
    }
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="{A_NS}" xmlns:r="{R_NS}" xmlns:p="{P_NS}">
  <p:cSld><p:spTree>
    <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
    <p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>
    {nested}
  </p:spTree></p:cSld>
</p:sld>"#
    );
    let mut parts = Parts::new();
    parts.put("ppt/slides/slide1.xml", xml.into_bytes())?;
    let mut out = Vec::new();
    pkg.rewrite(parts, &mut out)?;

    let mut pres = Presentation::open(Cursor::new(&out), Limits::default())?;
    let slide_id = pres.slides()[0].id;
    let visual = pres.resolved_visual_slide(slide_id)?;
    // Depth > 16 is safely pruned without stack overflow
    assert!(!visual.graphics.iter().any(|g| g.id == ObjectId(999)));
    Ok(())
}

#[test]
fn real_office10_sample_pptx_resolves_all_slides() -> io::Result<()> {
    let sample = Path::new(r"D:\Project\REA\.toolchains\office10-samples\06-字符混排与母版.pptx");
    if !sample.exists() {
        return Ok(());
    }
    let bytes = fs::read(sample)?;
    let mut pres = Presentation::open(Cursor::new(&bytes), Limits::default())?;
    assert!(!pres.slides().is_empty());
    let mut total_graphics = 0usize;
    for info in pres.slides().to_vec() {
        let visual = pres.resolved_visual_slide(info.id)?;
        total_graphics += visual.graphics.len();
    }
    assert!(
        total_graphics > 0,
        "expected real PowerPoint fixture to resolve at least one graphic"
    );
    Ok(())
}
