//! CSV and TSV exchange of rectangular display values. Input limits come from the caller.
use wenlan_model::ModelError;

pub fn encode(rows: &[Vec<String>], delimiter: char) -> Result<String, ModelError> {
    validate_separator(delimiter)?;
    let mut output = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i != 0 {
            output.push_str("\r\n");
        }
        for (j, cell) in row.iter().enumerate() {
            if j != 0 {
                output.push(delimiter);
            }
            if cell.contains([delimiter, '"', '\r', '\n']) || (cell.is_empty() && row.len() == 1) {
                output.push('"');
                output.push_str(&cell.replace('"', "\"\""));
                output.push('"');
            } else {
                output.push_str(cell);
            }
        }
    }
    Ok(output)
}

fn validate_separator(delimiter: char) -> Result<(), ModelError> {
    if matches!(delimiter, ',' | '\t' | ';') {
        Ok(())
    } else {
        Err(ModelError::new("invalid field separator"))
    }
}

pub fn decode(
    input: &str,
    delimiter: char,
    max_rows: usize,
    max_columns: usize,
) -> Result<Vec<Vec<String>>, ModelError> {
    validate_separator(delimiter)?;
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let mut chars = input.chars().peekable();
    let mut rows = Vec::new();
    loop {
        if rows.len() == max_rows {
            return Err(ModelError::new("row import budget exceeded"));
        }
        let mut row = Vec::new();
        loop {
            if row.len() == max_columns {
                return Err(ModelError::new("column import budget exceeded"));
            }
            let mut value = String::new();
            if chars.next_if_eq(&'"').is_some() {
                loop {
                    match chars.next() {
                        Some('"') if chars.next_if_eq(&'"').is_some() => value.push('"'),
                        Some('"') => break,
                        Some(c) => value.push(c),
                        None => return Err(ModelError::new("unterminated quoted field")),
                    }
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c == delimiter || matches!(c, '\r' | '\n') {
                        break;
                    }
                    if c == '"' {
                        return Err(ModelError::new("unescaped quote"));
                    }
                    value.push(c);
                    chars.next();
                }
            }
            row.push(value);
            match chars.next() {
                Some(c) if c == delimiter => continue,
                Some('\r') => {
                    chars.next_if_eq(&'\n');
                }
                Some('\n') | None => {}
                _ => return Err(ModelError::new("unexpected character after quoted field")),
            }
            break;
        }
        rows.push(row);
        if chars.peek().is_none() {
            return Ok(rows);
        }
    }
}
