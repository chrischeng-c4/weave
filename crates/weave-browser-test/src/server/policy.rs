//! The change of a policy header, so that the browser reports to the server.

/// The policy header with `uri` as one more address for the reports. Each
/// rule stays.
///
/// A comma separates two policies. A second directive of one name is ignored,
/// so the address goes into a `report-uri` that is there. `report-to` goes: a
/// browser that has it ignores `report-uri`.
pub(crate) fn with_report_uri(value: &[u8], uri: &str) -> Vec<u8> {
    let policies: Vec<Vec<u8>> = value
        .split(|byte| *byte == b',')
        .map(|policy| one_policy(policy, uri))
        .collect();
    policies.join(&b","[..])
}

fn one_policy(policy: &[u8], uri: &str) -> Vec<u8> {
    let mut found = false;
    let mut directives: Vec<Vec<u8>> = Vec::new();
    // Each directive that is a rule keeps its bytes.
    for directive in policy.split(|byte| *byte == b';') {
        let name = directive
            .trim_ascii_start()
            .split(u8::is_ascii_whitespace)
            .next()
            .unwrap_or_default();
        if name.eq_ignore_ascii_case(b"report-to") {
            continue;
        }
        // A browser ignores a directive that is no ASCII.
        if name.eq_ignore_ascii_case(b"report-uri") && !directive.is_ascii() {
            continue;
        }
        let mut directive = directive.to_vec();
        if !found && name.eq_ignore_ascii_case(b"report-uri") {
            found = true;
            directive.truncate(directive.trim_ascii_end().len());
            directive.push(b' ');
            directive.extend_from_slice(uri.as_bytes());
        }
        directives.push(directive);
    }
    if !found {
        // After the last directive that is not empty.
        while directives
            .last()
            .is_some_and(|last| last.trim_ascii().is_empty())
        {
            directives.pop();
        }
        let space = if directives.is_empty() { "" } else { " " };
        directives.push(format!("{space}report-uri {uri}").into_bytes());
    }
    directives.join(&b";"[..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(value: &str) -> String {
        String::from_utf8(with_report_uri(value.as_bytes(), "/r")).unwrap()
    }

    #[test]
    fn a_policy_gets_the_address() {
        assert_eq!(
            changed("default-src 'none'; img-src 'self'"),
            "default-src 'none'; img-src 'self'; report-uri /r"
        );
        assert_eq!(
            changed("default-src 'none';"),
            "default-src 'none'; report-uri /r"
        );
        assert_eq!(changed(""), "report-uri /r");
    }

    /// A second directive of one name is ignored, so the address goes into the
    /// one that is there, and its own address stays.
    #[test]
    fn an_address_of_the_app_stays() {
        assert_eq!(
            changed("default-src 'none'; Report-URI /theirs; img-src 'self'"),
            "default-src 'none'; Report-URI /theirs /r; img-src 'self'"
        );
    }

    /// A browser that has `report-to` ignores `report-uri`.
    #[test]
    fn report_to_is_removed() {
        assert_eq!(
            changed("default-src 'none'; REPORT-TO csp; img-src 'self'"),
            "default-src 'none'; img-src 'self'; report-uri /r"
        );
    }

    /// A comma separates two policies of one header.
    #[test]
    fn each_policy_of_one_header_gets_the_address() {
        assert_eq!(
            changed("default-src 'none', img-src 'self'; report-to a"),
            "default-src 'none'; report-uri /r, img-src 'self'; report-uri /r"
        );
    }

    /// Only the reporting changes, also for bytes that are no text.
    #[test]
    fn other_directives_keep_their_bytes() {
        let value = b"img-src \xff 'self';\tscript-src\t'none'";
        let mut expected = value.to_vec();
        expected.extend_from_slice(b"; report-uri /r");
        assert_eq!(with_report_uri(value, "/r"), expected);
    }

    /// A browser ignores a directive that is no ASCII, so its address would
    /// get no report, and neither would ours in it.
    #[test]
    fn a_report_uri_that_is_no_ascii_is_replaced() {
        assert_eq!(
            with_report_uri(b"img-src 'self'; report-uri /\xff", "/r"),
            b"img-src 'self'; report-uri /r"
        );
    }

    /// Names that only start like a reporting directive are rules.
    #[test]
    fn a_name_that_only_starts_alike_is_not_changed() {
        assert_eq!(
            changed("report-uris /a; report-tox b"),
            "report-uris /a; report-tox b; report-uri /r"
        );
    }
}
