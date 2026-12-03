use quick_xml::{events::Event, Reader};

pub(crate) struct XmlEvents<'a> {
    reader: Reader<&'a [u8]>,
    depth: usize,
    finished: bool,
    pub(super) warning: Option<String>,
}

impl<'a> XmlEvents<'a> {
    pub(super) fn new(xml: &'a str) -> Self {
        Self {
            reader: Reader::from_str(xml),
            depth: 0,
            finished: false,
            warning: None,
        }
    }
}

impl<'a> Iterator for XmlEvents<'a> {
    type Item = Event<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        match self.reader.read_event() {
            Ok(Event::Eof) => {
                self.finished = true;
                if self.depth > 0 && self.warning.is_none() {
                    self.warning = Some(format!("{} unclosed element(s)", self.depth));
                }
                None
            }
            Ok(event) => {
                match &event {
                    Event::Start(_) => self.depth = self.depth.saturating_add(1),
                    Event::End(_) if self.depth > 0 => self.depth -= 1,
                    Event::End(_) if self.warning.is_none() => {
                        self.warning = Some("unmatched closing element".into());
                    }
                    _ => {}
                }
                Some(event)
            }
            Err(error) => {
                self.finished = true;
                if self.warning.is_none() {
                    self.warning = Some(error.to_string());
                }
                None
            }
        }
    }
}
