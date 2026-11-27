use super::*;
pub(super) fn read(source: impl Read, s: &mut Worksheet) -> io::Result<()> {
    let n = doc(source, "comments")?;
    let authors = n
        .child("authors")
        .ok_or_else(|| bad("missing comment author table"))?;
    if let Some(list) = n.child("commentList") {
        for c in list.all("comment") {
            let name = authors
                .children
                .get(val::<usize>(c.req("authorId")?)?)
                .ok_or_else(|| bad("bad comment author index"))?;
            let t = c.child("text").map(Node::rich).unwrap_or_default();
            s.notes.insert(
                coord(c.req("ref")?)?,
                Note {
                    author: name.text.clone(),
                    text: t,
                },
            );
        }
    }
    Ok(())
}
pub(super) fn write(p: &mut Parts, s: &Worksheet, index: usize) -> io::Result<()> {
    if s.notes.is_empty() {
        return Ok(());
    }
    let comment = format!("xl/comments/comment{index}.xml");
    let vml = format!("xl/drawings/notes{index}.vml");
    p.rel(&s.part, "rIdComments", &format!("{REL}/comments"), &comment)?;
    p.rel(&s.part, "rIdNotes", &format!("{REL}/vmlDrawing"), &vml)?;
    p.content_type(
        &comment,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml",
    )?;
    p.content_type(
        &vml,
        "application/vnd.openxmlformats-officedocument.vmlDrawing",
    )?;
    let authors: BTreeSet<_> = s.notes.values().map(|n| n.author.as_str()).collect();
    let ids: BTreeMap<_, _> = authors
        .into_iter()
        .enumerate()
        .map(|(i, a)| (a, i))
        .collect();
    p.stream(&comment,|w|{write!(w,"{HEADER}<comments xmlns=\"{MAIN}\"><authors>")?;for name in ids.keys(){write!(w,"<author>{}</author>",esc(name))?}write!(w,"</authors><commentList>")?;for(&(r,c),n)in &s.notes{write!(w,"<comment ref=\"{}\" authorId=\"{}\"><text><t xml:space=\"preserve\">{}</t></text></comment>",address(r,c)?,ids[n.author.as_str()],esc(&n.text))?}write!(w,"</commentList></comments>")})?;
    p.stream(&vml,|w|{write!(w,r##"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype>"##)?;for(i,&(r,c)) in s.notes.keys().enumerate(){write!(w,r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style="position:absolute;width:108pt;height:60pt;visibility:hidden" fillcolor="#ffffe1" o:insetmode="auto"><v:fill color2="#ffffe1"/><v:shadow on="t" color="black" obscured="t"/><v:path o:connecttype="none"/><v:textbox><div/></v:textbox><x:ClientData ObjectType="Note"><x:MoveWithCells/><x:SizeWithCells/><x:AutoFill>False</x:AutoFill><x:Row>{r}</x:Row><x:Column>{c}</x:Column></x:ClientData></v:shape>"##,1025+i)?}write!(w,"</xml>")})
}
