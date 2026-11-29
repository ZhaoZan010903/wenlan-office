use super::*;
use crate::platform::PixelRect;
impl InputWindow {
    fn native_offset(&self, units: usize, markdown: bool) -> io::Result<usize> {
        if !markdown && units <= self.text.encode_utf16().count() {
            return Ok(self.origin + units);
        }
        let mut count = 0;
        for (byte, c) in self.text.char_indices() {
            if count == units {
                return Ok(self.origin + byte);
            }
            count += c.len_utf16();
        }
        if count == units {
            return Ok(self.origin + self.text.len());
        }
        Err(invalid("输入选区未落在字符边界"))
    }
    fn relative(&self, native: usize, markdown: bool) -> Option<usize> {
        let i = native.checked_sub(self.origin)?;
        if markdown {
            Some(self.text.get(..i)?.encode_utf16().count())
        } else {
            (i <= self.text.encode_utf16().count()).then_some(i)
        }
    }
}
impl Writing {
    pub fn input_window(&self) -> io::Result<InputWindow> {
        const NEAR: usize = 2048;
        let (anchor, head) = self.selection();
        let selected = self.selected();
        let limit = self.len();
        let truncated = selected.len() > 16 * 1024;
        let (a, b) = if truncated {
            (head, head)
        } else {
            (selected.start, selected.end)
        };
        let mut start = a.saturating_sub(NEAR);
        let mut end = (b.saturating_add(NEAR)).min(limit);
        let text = match &self.body {
            Body::Markdown { doc, .. } => {
                let s = doc.source();
                while !s.is_char_boundary(start) {
                    start -= 1;
                }
                while !s.is_char_boundary(end) {
                    end += 1;
                }
                s[start..end].into()
            }
            Body::Text { doc, .. } => {
                if start > 0
                    && start < limit
                    && (0xdc00..=0xdfff)
                        .contains(&doc.slice_utf16(start..start + 1).map_err(invalid)?[0])
                {
                    start -= 1;
                }
                if end < limit
                    && end > 0
                    && (0xd800..=0xdbff)
                        .contains(&doc.slice_utf16(end - 1..end).map_err(invalid)?[0])
                {
                    end += 1;
                }
                self.slice(start..end)?
            }
        };
        let mut w = InputWindow {
            text,
            origin: start,
            anchor: 0,
            head: 0,
            revision: self.revision(),
            original: (anchor, head),
            truncated,
        };
        w.head = w
            .relative(head, self.is_markdown())
            .ok_or_else(|| invalid("输入上下文未包含光标"))?;
        w.anchor = if truncated {
            w.head
        } else {
            w.relative(anchor, self.is_markdown())
                .ok_or_else(|| invalid("输入上下文未包含选区"))?
        };
        Ok(w)
    }
    fn resolve_acp(&self, window: &InputWindow, r: Range<usize>) -> io::Result<Range<usize>> {
        if window.revision != self.revision() || r.start > r.end {
            return Err(invalid("输入上下文已改变"));
        }
        if window.truncated && r == (window.head..window.head) {
            return Ok(
                window.original.0.min(window.original.1)..window.original.0.max(window.original.1)
            );
        }
        Ok(window.native_offset(r.start, self.is_markdown())?
            ..window.native_offset(r.end, self.is_markdown())?)
    }
    pub fn apply_ime(
        &mut self,
        window: &InputWindow,
        r: Range<usize>,
        text: &str,
    ) -> io::Result<()> {
        let change = self.resolve_acp(window, r)?;
        self.preedit = None;
        self.replace(change, text)
    }
    pub fn ime_select(
        &mut self,
        window: &InputWindow,
        r: Range<usize>,
        active_start: bool,
    ) -> io::Result<()> {
        let range = self.resolve_acp(window, r)?;
        if active_start {
            self.select(range.end, range.start)?
        } else {
            self.select(range.start, range.end)?
        }
        self.reveal();
        Ok(())
    }
    pub fn snapshot(&self, w: &InputWindow, bounds: iced::Rectangle, dpi: f32) -> Snapshot {
        let px = |r: Rect| PixelRect {
            left: ((bounds.x + r.x as f32) * dpi).floor() as i32,
            top: ((bounds.y + r.y as f32) * dpi).floor() as i32,
            right: ((bounds.x + (r.x + r.width.max(1.)) as f32) * dpi).ceil() as i32,
            bottom: ((bounds.y + (r.y + r.height.max(1.)) as f32) * dpi).ceil() as i32,
        };
        let selected = self.selected();
        let original = w
            .relative(selected.start, self.is_markdown())
            .zip(w.relative(selected.end, self.is_markdown()))
            .map(|(a, b)| a..b)
            .unwrap_or(w.anchor.min(w.head)..w.anchor.max(w.head));
        let mut text = w.text.clone();
        let mut selection = w.anchor.min(w.head)..w.anchor.max(w.head);
        let mut active_at_start = w.head < w.anchor;
        let mut active = w.head;
        let mut length = 0;
        if let Some((pre, cursor)) = &self.preedit {
            length = pre.encode_utf16().count();
            let mut units: Vec<u16> = text.encode_utf16().collect();
            units.splice(original.clone(), pre.encode_utf16());
            text = String::from_utf16_lossy(&units);
            let at = |byte| original.start + pre.get(..byte).unwrap_or(pre).encode_utf16().count();
            let (a, b) = cursor.unwrap_or((pre.len(), pre.len()));
            let a = at(a);
            let b = at(b);
            selection = a.min(b)..a.max(b);
            active_at_start = b < a;
            active = b;
        }
        let mut carets = vec![];
        let mut glyphs = vec![];
        let mut push = |a: usize, b: usize, h: &scene::HitBox| {
            glyphs.push((a..b, px(h.rect)));
            let edge = |right| {
                px(Rect {
                    x: if right {
                        h.rect.x + h.rect.width
                    } else {
                        h.rect.x
                    },
                    width: 1.,
                    ..h.rect
                })
            };
            carets.push((a, edge(h.rtl)));
            if a != b {
                carets.push((b, edge(!h.rtl)));
            }
        };
        for h in &self.boxes {
            if let (Some(mut a), Some(mut b)) = (
                w.relative(h.lo, self.is_markdown()),
                w.relative(h.hi, self.is_markdown()),
            ) {
                if self.preedit.is_some() {
                    if b <= original.start {
                    } else if a >= original.end {
                        a = a - original.len() + length;
                        b = b - original.len() + length;
                    } else {
                        continue;
                    }
                }
                push(a, b, h);
            }
        }
        if self.preedit.is_some() {
            for h in &self.draft_boxes {
                push(original.start + h.lo, original.start + h.hi, h);
            }
        }
        carets.retain(|(i, _)| *i != active);
        carets.push((active, px(self.caret)));
        Snapshot {
            text,
            selection,
            active_at_start,
            carets,
            glyphs,
            viewport: px(Rect {
                x: 0.,
                y: 0.,
                width: bounds.width.into(),
                height: bounds.height.into(),
            }),
        }
    }
    fn neighbor(&self, pos: usize, forward: bool) -> io::Result<usize> {
        let (a, b) = if forward {
            (pos, (pos + 128).min(self.len()))
        } else {
            (pos.saturating_sub(128), pos)
        };
        let mut a = a;
        let mut b = b;
        if let Body::Markdown { doc, .. } = &self.body {
            while !doc.source().is_char_boundary(a) {
                a -= 1
            }
            while !doc.source().is_char_boundary(b) {
                b += 1
            }
        }
        let s = self.slice(a..b)?;
        let sub = if forward {
            s.graphemes(true).next()
        } else {
            s.graphemes(true).next_back()
        }
        .unwrap_or("");
        let len = if self.is_markdown() {
            sub.len()
        } else {
            sub.encode_utf16().count()
        };
        Ok(if forward {
            pos + len
        } else {
            pos.saturating_sub(len)
        })
    }
    pub fn key(&mut self, key: Key, shift: bool) -> io::Result<()> {
        let (anchor, head) = self.selection();
        let selected = self.selected();
        match key {
            Key::SelectAll => return self.select(0, self.len()),
            Key::Enter | Key::Tab | Key::Backspace | Key::InsertRow if self.is_markdown() => {
                let Body::Markdown { doc, .. } = &mut self.body else {
                    return Ok(());
                };
                let rev = doc.revision;
                match key {
                    Key::Enter => doc.enter(4)?,
                    Key::InsertRow => doc.table_insert_below()?,
                    Key::Tab => {
                        if matches!(
                            doc.blocks().get(doc.block_at(head)).map(|b| &b.kind),
                            Some(BlockKind::Table)
                        ) {
                            doc.table_tab(shift)?
                        } else {
                            doc.indent_selection(4, shift)?
                        }
                    }
                    Key::Backspace => doc.backspace(4)?,
                    _ => {}
                }
                if doc.revision != rev {
                    self.changed()
                } else {
                    self.reveal()
                }
                return Ok(());
            }
            Key::Enter | Key::InsertRow => return self.insert("\n"),
            Key::Tab => return self.insert("\t"),
            Key::Backspace | Key::Delete => {
                let r = if !selected.is_empty() {
                    selected
                } else if matches!(key, Key::Backspace) {
                    self.neighbor(head, false)?..head
                } else {
                    head..self.neighbor(head, true)?
                };
                if !r.is_empty() {
                    self.replace(r, "")?
                }
                return Ok(());
            }
            _ => {}
        }
        let target = match key {
            Key::Left if !shift && !selected.is_empty() => selected.start,
            Key::Right if !shift && !selected.is_empty() => selected.end,
            Key::Left => self.neighbor(head, false)?,
            Key::Right => self.neighbor(head, true)?,
            Key::Home => self.line(self.line_at(head))?.start,
            Key::End => self.line(self.line_at(head))?.end,
            Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                let line = self.line_at(head);
                let source = self.line(line)?;
                let by = if matches!(key, Key::PageUp | Key::PageDown) {
                    self.visible_rows.max(1)
                } else {
                    1
                };
                let i = if matches!(key, Key::Up | Key::PageUp) {
                    line.saturating_sub(by)
                } else {
                    (line + by).min(self.count_lines().saturating_sub(1))
                };
                let r = self.line(i)?;
                let mut p = (r.start + head.saturating_sub(source.start)).min(r.end);
                match &self.body {
                    Body::Markdown { doc, .. } => {
                        while !doc.source().is_char_boundary(p) {
                            p -= 1;
                        }
                    }
                    Body::Text { doc, .. } => {
                        if p > r.start
                            && p < r.end
                            && (0xdc00..=0xdfff)
                                .contains(&doc.slice_utf16(p..p + 1).map_err(invalid)?[0])
                        {
                            p -= 1;
                        }
                    }
                }
                p
            }
            _ => head,
        };
        self.select(if shift { anchor } else { target }, target)?;
        self.reveal();
        Ok(())
    }
    pub fn keyboard(&mut self, e: &keyboard::Event) -> io::Result<Effect> {
        use keyboard::{Key as K, key::Named};
        let keyboard::Event::KeyPressed {
            key,
            modifiers,
            text,
            ..
        } = e
        else {
            return Ok(Effect::None);
        };
        if self.preedit.is_some() {
            return Ok(Effect::None);
        }
        if modifiers.command() {
            match key.as_ref() {
                K::Character("a") => self.key(Key::SelectAll, false)?,
                K::Character("c") => return self.update(WritingMsg::Copy),
                K::Character("x") => {
                    let r = self.selected();
                    let t = self.slice(r.clone())?;
                    if !r.is_empty() {
                        self.replace(r, "")?
                    }
                    return Ok(Effect::Copy(t));
                }
                K::Character("z") => {
                    return self.update(if modifiers.shift() {
                        WritingMsg::Redo
                    } else {
                        WritingMsg::Undo
                    });
                }
                K::Character("y") => return self.update(WritingMsg::Redo),
                K::Named(Named::Enter) => self.key(Key::InsertRow, false)?,
                _ => {}
            }
            return Ok(Effect::None);
        }
        if modifiers.alt() {
            return Ok(Effect::None);
        }
        let action = match key.as_ref() {
            K::Named(Named::ArrowLeft) => Some(Key::Left),
            K::Named(Named::ArrowRight) => Some(Key::Right),
            K::Named(Named::ArrowUp) => Some(Key::Up),
            K::Named(Named::ArrowDown) => Some(Key::Down),
            K::Named(Named::PageUp) => Some(Key::PageUp),
            K::Named(Named::PageDown) => Some(Key::PageDown),
            K::Named(Named::Home) => Some(Key::Home),
            K::Named(Named::End) => Some(Key::End),
            K::Named(Named::Enter) => Some(Key::Enter),
            K::Named(Named::Tab) => Some(Key::Tab),
            K::Named(Named::Backspace) => Some(Key::Backspace),
            K::Named(Named::Delete) => Some(Key::Delete),
            _ => None,
        };
        if let Some(action) = action {
            self.key(action, modifiers.shift())?
        } else if let Some(t) = text
            .as_ref()
            .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        {
            if let Body::Markdown { doc, .. } = &mut self.body
                && t.chars().count() == 1
                && let Some(c) = t.chars().next()
                && "()[]{}\"'\x60".contains(c)
            {
                let rev = doc.revision;
                doc.type_pair(c)?;
                if doc.revision != rev {
                    self.changed()
                } else {
                    self.reveal()
                }
            } else {
                self.insert(t)?
            }
        }
        Ok(Effect::None)
    }
    pub fn pointer_down(&mut self, x: f32, y: f32, extend: bool) -> io::Result<Effect> {
        if let Some((_, i, msg)) = self
            .tools
            .iter()
            .find(|(r, _, _)| {
                f64::from(x) >= r.x
                    && f64::from(x) < r.x + r.width
                    && f64::from(y) >= r.y
                    && f64::from(y) < r.y + r.height
            })
            .cloned()
        {
            self.active_fence = Some(i);
            if let Body::Markdown { doc, .. } = &mut self.body {
                let Some(block) = doc.blocks().get(i) else {
                    return Ok(Effect::None);
                };
                let head = block.body.start;
                doc.select(head, head)?;
            }
            let language = matches!(msg, WritingMsg::LanguagePicker);
            let effect = self.update(msg)?;
            return Ok(if language && self.panel.languages {
                Effect::FocusLanguage
            } else {
                effect
            });
        }
        self.hit(x, y, extend)?;
        Ok(Effect::None)
    }
    pub fn hit(&mut self, x: f32, y: f32, extend: bool) -> io::Result<()> {
        self.preedit = None;
        let (x, y) = (f64::from(x), f64::from(y));
        let marker =
            markdown_inset(f64::from(self.screen_width) - if self.wide { 180. } else { 0. });
        let in_gutter = if self.is_markdown() {
            (marker - 1. ..marker + 17.).contains(&x)
        } else {
            (0. ..40.).contains(&x)
        };
        if in_gutter
            && !extend
            && let Some((_, number, task)) = self.gutter.iter().find(|(r, _, _)| r.contains(&y))
        {
            let number = *number;
            if *task {
                return self.update(WritingMsg::ToggleTask(number)).map(|_| ());
            }
            if !self.is_markdown() {
                let at = self.line(number)?.start;
                self.select(at, at)?;
                return self.update(WritingMsg::Bookmark).map(|_| ());
            }
        }
        let Some(best) = self.boxes.iter().min_by(|a, b| {
            let score2 = |r: Rect| {
                (y - y.clamp(r.y, r.y + r.height)).abs() * 10000.
                    + (x - x.clamp(r.x, r.x + r.width)).abs()
            };
            score2(a.rect).total_cmp(&score2(b.rect))
        }) else {
            return Ok(());
        };
        let at = if (x < best.rect.x + best.rect.width * 0.5) != best.rtl {
            best.lo
        } else {
            best.hi
        };
        self.select(if extend { self.selection().0 } else { at }, at)?;
        self.reveal();
        Ok(())
    }
}
