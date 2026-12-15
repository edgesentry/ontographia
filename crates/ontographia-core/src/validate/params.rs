use crate::intent::Intent;

pub(super) fn param_name(mut index: usize) -> String {
    let mut digits = [0u8; 20];
    let mut len = 0;
    loop {
        digits[len] = b'0' + (index % 10) as u8;
        len += 1;
        index /= 10;
        if index == 0 {
            break;
        }
    }
    let mut s = String::with_capacity(6 + len);
    s.push_str("param_");
    while len > 0 {
        len -= 1;
        s.push(digits[len] as char);
    }
    s
}

pub(super) fn bind_filter_params_entries(intent: &Intent) -> Vec<(String, &serde_json::Value)> {
    let mut entries = Vec::with_capacity(
        intent.filter.len()
            + intent
                .not_exists
                .iter()
                .map(|sub| sub.filter.len())
                .sum::<usize>(),
    );
    let mut param_index = 0usize;
    for f in &intent.filter {
        entries.push((param_name(param_index), &f.value));
        param_index += 1;
    }
    for sub in &intent.not_exists {
        for f in &sub.filter {
            entries.push((param_name(param_index), &f.value));
            param_index += 1;
        }
    }
    entries
}
