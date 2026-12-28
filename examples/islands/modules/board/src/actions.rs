use sofie::prelude::*;

use crate::note::{CreateNote, Note};

pub async fn write_note(input: CreateNote) -> Result<Note> {
    Note::create(input, ())
}
