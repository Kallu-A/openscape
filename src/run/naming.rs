const LONGEST_FILE_NAME: usize = 80;

pub fn file_name(label: &str) -> String {
    let words = label
        .to_lowercase()
        .chars()
        .map(|character| match character {
            'à' | 'â' | 'ä' | 'á' | 'ą' => "a".to_string(),
            'ç' | 'ć' => "c".to_string(),
            'é' | 'è' | 'ê' | 'ë' | 'ę' => "e".to_string(),
            'î' | 'ï' | 'í' => "i".to_string(),
            'ô' | 'ö' | 'ó' => "o".to_string(),
            'ù' | 'û' | 'ü' | 'ú' => "u".to_string(),
            'ł' => "l".to_string(),
            'ń' => "n".to_string(),
            'ś' => "s".to_string(),
            'ź' | 'ż' => "z".to_string(),
            'ÿ' => "y".to_string(),
            'ß' => "ss".to_string(),
            'œ' => "oe".to_string(),
            'æ' => "ae".to_string(),
            other => other.to_string(),
        })
        .collect::<String>()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    let mut name = String::new();
    for word in words {
        if !name.is_empty() && name.len() + 1 + word.len() > LONGEST_FILE_NAME {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(&word);
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_file_is_named_after_the_address() {
        assert_eq!(
            file_name("Place du Capitole 31000 Toulouse"),
            "place-du-capitole-31000-toulouse"
        );
        assert_eq!(file_name("Place du Molard 2 1204 Genève"), "place-du-molard-2-1204-geneve");
        assert_eq!(file_name("Zürich, Bahnhofstraße"), "zurich-bahnhofstrasse");
        assert_eq!(file_name("Rynek Główny 1, Kraków"), "rynek-glowny-1-krakow");
        let endless = file_name(&"Rothrist,Moosleerau,Winznau,".repeat(40));
        assert!(endless.len() <= LONGEST_FILE_NAME && endless.starts_with("rothrist-moosleerau") && !endless.ends_with('-'));
    }
}
