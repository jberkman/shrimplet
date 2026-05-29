use pulldown_cmark::{Event, html, Options, Parser};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;

const MAX_BODY: usize = 10 * 1024 * 1024; // 10 MiB

// --- Storage trait ---

trait Storage {
    fn list_pages(&self) -> io::Result<Vec<String>>;
    fn read_page(&self, page: &str) -> io::Result<Option<String>>;
    fn write_page(&self, page: &str, content: &str) -> io::Result<()>;
    fn delete_page(&self, page: &str) -> io::Result<()>;
    fn list_files(&self, page: &str) -> io::Result<Vec<String>>;
    fn read_file(&self, page: &str, filename: &str) -> io::Result<Option<Vec<u8>>>;
    fn write_file(&self, page: &str, filename: &str, data: &[u8]) -> io::Result<()>;
}

struct DiskStorage {
    root: PathBuf,
}

impl Storage for DiskStorage {
    fn list_pages(&self) -> io::Result<Vec<String>> {
        let mut pages = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.root) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.ends_with(".md") {
                    pages.push(name.trim_end_matches(".md").to_string());
                }
            }
        }
        pages.sort();
        Ok(pages)
    }

    fn read_page(&self, page: &str) -> io::Result<Option<String>> {
        let path = self.root.join(format!("{page}.md"));
        if path.exists() {
            fs::read_to_string(&path).map(Some)
        } else {
            Ok(None)
        }
    }

    fn write_page(&self, page: &str, content: &str) -> io::Result<()> {
        fs::write(self.root.join(format!("{page}.md")), content)
    }

    fn delete_page(&self, page: &str) -> io::Result<()> {
        let path = self.root.join(format!("{page}.md"));
        if path.exists() {
            fs::remove_file(&path)
        } else {
            Ok(())
        }
    }

    fn list_files(&self, page: &str) -> io::Result<Vec<String>> {
        let dir = self.root.join("_files").join(page);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut files: Vec<String> = fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        files.sort();
        Ok(files)
    }

    fn read_file(&self, page: &str, filename: &str) -> io::Result<Option<Vec<u8>>> {
        let path = self.root.join("_files").join(page).join(filename);
        if path.exists() {
            fs::read(&path).map(Some)
        } else {
            Ok(None)
        }
    }

    fn write_file(&self, page: &str, filename: &str, data: &[u8]) -> io::Result<()> {
        let dir = self.root.join("_files").join(page);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(filename), data)
    }
}

fn main() {
    let wiki_dir = std::env::var("SHRIMPLET_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ".".into());
    let site_name = std::env::var("SHRIMPLET_NAME").unwrap_or_else(|_| "shrimplet".into());
    let storage = DiskStorage {
        root: PathBuf::from(wiki_dir),
    };

    let mut reader = BufReader::new(io::stdin().lock());
    let mut stdout = io::stdout().lock();
    let mut buf = Vec::new();

    let request_line = match parse_request_line(&mut reader) {
        Ok((m, p, v)) => {
            let line = format!("{m} {p} {v}");
            let http11 = v.contains("1.1");
            match handle_parsed(&storage, &site_name, &m, &p, http11, &mut reader, &mut buf) {
                Ok(()) => {}
                Err(e) => {
                    log_err(&e.to_string());
                    buf.clear();
                    let _ = write_response(&mut buf, http11, 500, "Internal Server Error", "Internal server error.");
                }
            }
            line
        }
        Err(e) => {
            log_err(&e.to_string());
            let _ = write_response(&mut buf, false, 400, "Bad Request", "Bad request.");
            "-".to_string()
        }
    };

    let status = parse_status_from_response(&buf);
    log_request(&request_line, status, buf.len());

    let _ = stdout.write_all(&buf);
    let _ = stdout.flush();
}

fn parse_status_from_response(resp: &[u8]) -> u16 {
    let s = String::from_utf8_lossy(resp);
    s.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn log_err(msg: &str) {
    let line = format!("shrimplet: {msg}\n");
    unsafe { libc::write(2, line.as_ptr() as *const libc::c_void, line.len()) };
}

fn log_request(request_line: &str, status: u16, size: usize) {
    let remote = std::env::var("REMOTE_HOST")
        .or_else(|_| std::env::var("REMOTE_ADDR"))
        .unwrap_or_else(|_| "-".to_string());

    let timestamp = now_clf();
    let line = format!("{remote} - - [{timestamp}] \"{request_line}\" {status} {size}\n");
    unsafe { libc::write(2, line.as_ptr() as *const libc::c_void, line.len()) };
}

fn now_clf() -> String {
    let mut tv = libc::timeval { tv_sec: 0, tv_usec: 0 };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::gettimeofday(&mut tv, std::ptr::null_mut());
        libc::localtime_r(&tv.tv_sec, &mut tm);
    }
    let months = ["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"];
    let tz_offset = tm.tm_gmtoff;
    let tz_sign = if tz_offset >= 0 { '+' } else { '-' };
    let tz_abs = tz_offset.unsigned_abs() as u64;
    let tz_hours = tz_abs / 3600;
    let tz_mins = (tz_abs % 3600) / 60;
    format!(
        "{:02}/{}/{:04}:{:02}:{:02}:{:02} {}{:02}{:02}",
        tm.tm_mday,
        months[tm.tm_mon as usize],
        tm.tm_year + 1900,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        tz_sign,
        tz_hours,
        tz_mins,
    )
}

fn handle_parsed(
    storage: &impl Storage,
    site_name: &str,
    method: &str,
    raw_path: &str,
    http11: bool,
    reader: &mut BufReader<impl Read>,
    out: &mut impl Write,
) -> io::Result<()> {
    let headers = parse_headers(reader)?;

    if http11 && !headers.contains_key("host") {
        return write_response(out, http11, 400, "Bad Request", "Missing Host header.");
    }

    let path = percent_decode(raw_path);
    let path = path.trim_matches('/');

    let (path, query) = match path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path, None),
    };

    match (method, path) {
        ("GET", "") | ("GET", "index") => {
            if let Some(q) = query {
                let params = parse_form_urlencoded(q);
                if let Some(new_page) = params.get("new") {
                    if !new_page.is_empty() && is_safe_page_name(new_page) {
                        return write_redirect(out, http11, &format!("/{}/edit", percent_encode(new_page)));
                    }
                }
            }
            serve_index(storage, site_name, http11, out)
        }
        ("GET", p) if p.ends_with("/edit") => {
            let page = p.trim_end_matches("/edit");
            serve_edit(storage, http11, page, out)
        }
        ("POST", p) if p.ends_with("/save") => {
            let page = p.trim_end_matches("/save");
            let body = read_body(reader, &headers)?;
            handle_save(storage, http11, page, &body, out)
        }
        ("POST", p) if p.ends_with("/upload") => {
            let page = p.trim_end_matches("/upload");
            let body = read_body(reader, &headers)?;
            let content_type = headers.get("content-type").cloned().unwrap_or_default();
            handle_upload(storage, http11, page, &content_type, &body, out)
        }
        ("POST", p) if p.ends_with("/delete") => {
            let page = p.trim_end_matches("/delete");
            handle_delete(storage, http11, page, out)
        }
        ("GET", p) if p.starts_with("_files/") => serve_file(storage, http11, p, out),
        ("GET", p) => serve_page(storage, http11, p, out),
        _ => write_response(out, http11, 405, "Method Not Allowed", "Method not allowed."),
    }
}

// --- Request parsing ---

fn parse_request_line(reader: &mut BufReader<impl Read>) -> io::Result<(String, String, String)> {
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let parts: Vec<&str> = line.trim().splitn(3, ' ').collect();
    if parts.len() < 2 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Bad request line"));
    }
    let method = parts[0].to_uppercase();
    let path = parts[1].to_string();
    let version = parts.get(2).unwrap_or(&"HTTP/1.0").to_string();
    Ok((method, path, version))
}

fn parse_headers(reader: &mut BufReader<impl Read>) -> io::Result<HashMap<String, String>> {
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((key, value)) = trimmed.split_once(':') {
            headers.insert(key.trim().to_lowercase(), value.trim().to_string());
        }
    }
    Ok(headers)
}

fn read_body(
    reader: &mut BufReader<impl Read>,
    headers: &HashMap<String, String>,
) -> io::Result<Vec<u8>> {
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if len > MAX_BODY {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Body too large"));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(body)
}

// --- Routing handlers ---

fn serve_index(storage: &impl Storage, site_name: &str, http11: bool, out: &mut impl Write) -> io::Result<()> {
    let pages = storage.list_pages()?;
    let escaped = html_escape(site_name);

    let mut body = format!("<html><head><title>{escaped}</title></head><body>\n");
    body.push_str(&format!("<h1>{escaped}</h1>\n"));
    if pages.is_empty() {
        body.push_str("<p>No pages yet.</p>\n");
    } else {
        body.push_str("<ul>\n");
        for page in &pages {
            body.push_str(&format!(
                "<li><a href=\"/{}\">{}</a></li>\n",
                percent_encode(page),
                html_escape(page)
            ));
        }
        body.push_str("</ul>\n");
    }
    body.push_str("<hr>\n");
    body.push_str("<form action=\"/\" method=\"get\">\n");
    body.push_str("<p>Create new page: <input type=\"text\" name=\"new\">\n");
    body.push_str("<input type=\"submit\" value=\"Create\"></p>\n");
    body.push_str("</form>\n");
    body.push_str("</body></html>\n");

    write_response(out, http11, 200, "OK", &body)
}

fn serve_page(storage: &impl Storage, http11: bool, page: &str, out: &mut impl Write) -> io::Result<()> {
    if !is_safe_page_name(page) {
        return write_response(out, http11, 400, "Bad Request", "Invalid page name.");
    }

    let content = match storage.read_page(page)? {
        Some(c) => c,
        None => return write_redirect(out, http11, &format!("/{}/edit", percent_encode(page))),
    };

    let rendered = render_markdown(&content);

    let mut body = format!(
        "<html><head><title>{}</title></head><body>\n",
        html_escape(page)
    );
    body.push_str(&rendered);
    body.push_str("<hr>\n");
    body.push_str(&format!(
        "<p><a href=\"/{}/edit\">Edit</a> | <a href=\"/\">Index</a></p>\n",
        percent_encode(page)
    ));

    let files = storage.list_files(page)?;
    if !files.is_empty() {
        body.push_str("<h2>Files</h2>\n<ul>\n");
        for f in &files {
            body.push_str(&format!(
                "<li><a href=\"/_files/{}/{}\">{}</a></li>\n",
                percent_encode(page),
                percent_encode(f),
                html_escape(f)
            ));
        }
        body.push_str("</ul>\n");
    }

    body.push_str("<h2>Upload file</h2>\n");
    body.push_str(&format!(
        "<form method=\"post\" action=\"/{}/upload\" enctype=\"multipart/form-data\">\n",
        percent_encode(page)
    ));
    body.push_str("<input type=\"file\" name=\"file\">\n");
    body.push_str("<input type=\"submit\" value=\"Upload\">\n");
    body.push_str("</form>\n");
    body.push_str("</body></html>\n");

    write_response(out, http11, 200, "OK", &body)
}

fn serve_edit(storage: &impl Storage, http11: bool, page: &str, out: &mut impl Write) -> io::Result<()> {
    if !is_safe_page_name(page) {
        return write_response(out, http11, 400, "Bad Request", "Invalid page name.");
    }

    let content = storage.read_page(page)?.unwrap_or_else(|| format!("# {page}\n"));

    let mut body = format!(
        "<html><head><title>Edit: {}</title></head><body>\n",
        html_escape(page)
    );
    body.push_str(&format!("<h1>Edit: {}</h1>\n", html_escape(page)));
    body.push_str(&format!(
        "<form method=\"post\" action=\"/{}/save\">\n",
        percent_encode(page)
    ));
    body.push_str(&format!(
        "<textarea name=\"content\" rows=\"20\" cols=\"80\">{}</textarea><br>\n",
        html_escape(&content)
    ));
    body.push_str("<input type=\"submit\" value=\"Save\">\n");
    body.push_str("</form>\n");
    body.push_str("<hr>\n");
    body.push_str(&format!(
        "<p><a href=\"/{}\">Back</a> | <a href=\"/\">Index</a></p>\n",
        percent_encode(page)
    ));
    body.push_str(&format!(
        "<form method=\"post\" action=\"/{}/delete\">\n",
        percent_encode(page)
    ));
    body.push_str("<input type=\"submit\" value=\"Delete this page\">\n");
    body.push_str("</form>\n");
    body.push_str("</body></html>\n");

    write_response(out, http11, 200, "OK", &body)
}

fn handle_save(
    storage: &impl Storage,
    http11: bool,
    page: &str,
    body: &[u8],
    out: &mut impl Write,
) -> io::Result<()> {
    if !is_safe_page_name(page) {
        return write_response(out, http11, 400, "Bad Request", "Invalid page name.");
    }

    let body_str = String::from_utf8_lossy(body);
    let params = parse_form_urlencoded(&body_str);
    let content = params.get("content").map(|s| s.as_str()).unwrap_or("");

    storage.write_page(page, content)?;

    write_redirect(out, http11, &format!("/{}", percent_encode(page)))
}

fn handle_upload(
    storage: &impl Storage,
    http11: bool,
    page: &str,
    content_type: &str,
    body: &[u8],
    out: &mut impl Write,
) -> io::Result<()> {
    if !is_safe_page_name(page) {
        return write_response(out, http11, 400, "Bad Request", "Invalid page name.");
    }

    let boundary = extract_boundary(content_type).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "Missing multipart boundary")
    })?;

    let (filename, file_data) = parse_multipart(body, &boundary).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "Could not parse multipart data")
    })?;

    if !is_safe_filename(&filename) {
        return write_response(out, http11, 400, "Bad Request", "Invalid filename.");
    }

    storage.write_file(page, &filename, file_data)?;

    write_redirect(out, http11, &format!("/{}", percent_encode(page)))
}

fn handle_delete(storage: &impl Storage, http11: bool, page: &str, out: &mut impl Write) -> io::Result<()> {
    if !is_safe_page_name(page) {
        return write_response(out, http11, 400, "Bad Request", "Invalid page name.");
    }

    storage.delete_page(page)?;

    write_redirect(out, http11, "/")
}

fn serve_file(storage: &impl Storage, http11: bool, path: &str, out: &mut impl Write) -> io::Result<()> {
    let rest = path.strip_prefix("_files/").unwrap_or(path);
    let parts: Vec<&str> = rest.splitn(2, '/').collect();
    if parts.len() != 2 {
        return write_response(out, http11, 404, "Not Found", "File not found.");
    }
    let (page, filename) = (parts[0], parts[1]);

    if !is_safe_page_name(page) || !is_safe_filename(filename) {
        return write_response(out, http11, 400, "Bad Request", "Invalid path.");
    }

    let data = match storage.read_file(page, filename)? {
        Some(d) => d,
        None => return write_response(out, http11, 404, "Not Found", "File not found."),
    };

    let mime = guess_mime(filename);
    let version = if http11 { "HTTP/1.1" } else { "HTTP/1.0" };

    write!(out, "{version} 200 OK\r\n")?;
    if http11 {
        write!(out, "Connection: close\r\n")?;
    }
    write!(out, "Content-Type: {mime}\r\n")?;
    write!(out, "Content-Length: {}\r\n", data.len())?;
    write!(out, "\r\n")?;
    out.write_all(&data)?;
    out.flush()
}

// --- Markdown rendering ---

fn render_markdown(input: &str) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let parser = Parser::new_ext(input, options).filter(|event| {
        !matches!(
            event,
            Event::Html(_) | Event::InlineHtml(_)
        )
    });
    let mut output = String::new();
    html::push_html(&mut output, parser);
    output
}

// --- HTTP response helpers ---

fn write_response(
    out: &mut impl Write,
    http11: bool,
    status: u16,
    reason: &str,
    body: &str,
) -> io::Result<()> {
    let version = if http11 { "HTTP/1.1" } else { "HTTP/1.0" };
    write!(out, "{version} {status} {reason}\r\n")?;
    if http11 {
        write!(out, "Connection: close\r\n")?;
    }
    write!(out, "Content-Type: text/html\r\n")?;
    write!(out, "Content-Length: {}\r\n", body.len())?;
    write!(out, "\r\n")?;
    write!(out, "{body}")?;
    out.flush()
}

fn write_redirect(out: &mut impl Write, http11: bool, location: &str) -> io::Result<()> {
    let version = if http11 { "HTTP/1.1" } else { "HTTP/1.0" };
    let body = format!("<html><body><a href=\"{location}\">Moved here</a></body></html>");
    write!(out, "{version} 302 Found\r\n")?;
    if http11 {
        write!(out, "Connection: close\r\n")?;
    }
    write!(out, "Location: {location}\r\n")?;
    write!(out, "Content-Type: text/html\r\n")?;
    write!(out, "Content-Length: {}\r\n", body.len())?;
    write!(out, "\r\n")?;
    write!(out, "{body}")?;
    out.flush()
}

// --- Encoding/escaping ---

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(val) = u8::from_str_radix(
                &String::from_utf8_lossy(&bytes[i + 1..i + 3]),
                16,
            ) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_form_urlencoded(s: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in s.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(percent_decode(k), percent_decode(v));
        }
    }
    map
}

// --- Multipart parsing (RFC 1867) ---

fn extract_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("boundary=") {
            return Some(val.trim_matches('"').to_string());
        }
    }
    None
}

fn parse_multipart<'a>(body: &'a [u8], boundary: &str) -> Option<(String, &'a [u8])> {
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();

    let start = find_subsequence(body, delim_bytes)?;
    let after_delim = start + delim_bytes.len();
    let after_crlf = find_subsequence(&body[after_delim..], b"\r\n")? + after_delim + 2;

    let header_end = find_subsequence(&body[after_crlf..], b"\r\n\r\n")? + after_crlf;
    let header_text = String::from_utf8_lossy(&body[after_crlf..header_end]);

    let filename = extract_filename(&header_text)?;

    let data_start = header_end + 4;
    let end_delim = format!("\r\n--{boundary}");
    let data_end = find_subsequence(&body[data_start..], end_delim.as_bytes())? + data_start;

    Some((filename, &body[data_start..data_end]))
}

fn extract_filename(headers: &str) -> Option<String> {
    for line in headers.lines() {
        if let Some(pos) = line.find("filename=\"") {
            let start = pos + 10;
            let rest = &line[start..];
            if let Some(end) = rest.find('"') {
                let name = &rest[..end];
                return Some(
                    name.rsplit(['/', '\\']).next().unwrap_or(name).to_string(),
                );
            }
        }
    }
    None
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

// --- Validation ---

fn is_safe_page_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_safe_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        && !name.starts_with('.')
}

// --- MIME guessing ---

fn guess_mime(filename: &str) -> &'static str {
    match filename.rsplit('.').next().map(|s| s.to_lowercase()).as_deref() {
        Some("txt") => "text/plain",
        Some("html") | Some("htm") => "text/html",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("pdf") => "application/pdf",
        Some("md") => "text/plain",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::BufReader;

    struct MemStorage {
        pages: RefCell<HashMap<String, String>>,
        files: RefCell<HashMap<(String, String), Vec<u8>>>,
    }

    impl MemStorage {
        fn new() -> Self {
            Self {
                pages: RefCell::new(HashMap::new()),
                files: RefCell::new(HashMap::new()),
            }
        }
    }

    impl Storage for MemStorage {
        fn list_pages(&self) -> io::Result<Vec<String>> {
            let mut pages: Vec<String> = self.pages.borrow().keys().cloned().collect();
            pages.sort();
            Ok(pages)
        }

        fn read_page(&self, page: &str) -> io::Result<Option<String>> {
            Ok(self.pages.borrow().get(page).cloned())
        }

        fn write_page(&self, page: &str, content: &str) -> io::Result<()> {
            self.pages.borrow_mut().insert(page.to_string(), content.to_string());
            Ok(())
        }

        fn delete_page(&self, page: &str) -> io::Result<()> {
            self.pages.borrow_mut().remove(page);
            Ok(())
        }

        fn list_files(&self, page: &str) -> io::Result<Vec<String>> {
            let mut files: Vec<String> = self.files.borrow()
                .keys()
                .filter(|(p, _)| p == page)
                .map(|(_, f)| f.clone())
                .collect();
            files.sort();
            Ok(files)
        }

        fn read_file(&self, page: &str, filename: &str) -> io::Result<Option<Vec<u8>>> {
            Ok(self.files.borrow().get(&(page.to_string(), filename.to_string())).cloned())
        }

        fn write_file(&self, page: &str, filename: &str, data: &[u8]) -> io::Result<()> {
            self.files.borrow_mut().insert(
                (page.to_string(), filename.to_string()),
                data.to_vec(),
            );
            Ok(())
        }
    }

    fn request(req: &str, storage: &impl Storage) -> Vec<u8> {
        let mut reader = BufReader::new(req.as_bytes());
        let mut out = Vec::new();
        let (method, path, version) = parse_request_line(&mut reader).unwrap();
        let http11 = version.contains("1.1");
        let _ = handle_parsed(storage, "test wiki", &method, &path, http11, &mut reader, &mut out);
        out
    }

    fn status_code(response: &[u8]) -> u16 {
        let s = String::from_utf8_lossy(response);
        s.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    fn header_value(response: &[u8], name: &str) -> Option<String> {
        let s = String::from_utf8_lossy(response);
        let needle = format!("{name}: ");
        for line in s.split("\r\n") {
            if line.to_lowercase().starts_with(&needle.to_lowercase()) {
                return Some(line[needle.len()..].to_string());
            }
        }
        None
    }

    fn response_body(response: &[u8]) -> String {
        let s = String::from_utf8_lossy(response);
        s.split_once("\r\n\r\n").unwrap().1.to_string()
    }

    // --- Validation ---

    #[test]
    fn page_name_alphanumeric() {
        assert!(is_safe_page_name("hello"));
        assert!(is_safe_page_name("Hello-World"));
        assert!(is_safe_page_name("page_1"));
        assert!(is_safe_page_name("ABC123"));
    }

    #[test]
    fn page_name_rejects_dots() {
        assert!(!is_safe_page_name("hello.world"));
        assert!(!is_safe_page_name(".hidden"));
    }

    #[test]
    fn page_name_rejects_special() {
        assert!(!is_safe_page_name(""));
        assert!(!is_safe_page_name(".."));
        assert!(!is_safe_page_name("a/b"));
        assert!(!is_safe_page_name("a\\b"));
        assert!(!is_safe_page_name("hello world"));
        assert!(!is_safe_page_name("café"));
        assert!(!is_safe_page_name("_files"));
        assert!(!is_safe_page_name("_anything"));
    }

    #[test]
    fn page_name_rejects_long() {
        let long = "a".repeat(201);
        assert!(!is_safe_page_name(&long));
        let ok = "a".repeat(200);
        assert!(is_safe_page_name(&ok));
    }

    #[test]
    fn filename_allows_dots() {
        assert!(is_safe_filename("photo.jpg"));
        assert!(is_safe_filename("archive.tar.gz"));
        assert!(is_safe_filename("README"));
    }

    #[test]
    fn filename_rejects_dotfiles() {
        assert!(!is_safe_filename(".hidden"));
        assert!(!is_safe_filename(".gitignore"));
    }

    #[test]
    fn filename_rejects_special() {
        assert!(!is_safe_filename(""));
        assert!(!is_safe_filename("a/b.txt"));
        assert!(!is_safe_filename("a\\b.txt"));
        assert!(!is_safe_filename("hello world.txt"));
    }

    // --- Encoding ---

    #[test]
    fn percent_encode_roundtrip() {
        assert_eq!(percent_decode(&percent_encode("hello world")), "hello world");
        assert_eq!(percent_decode(&percent_encode("a/b")), "a/b");
        assert_eq!(percent_encode("safe-name_1"), "safe-name_1");
    }

    #[test]
    fn percent_decode_plus() {
        assert_eq!(percent_decode("hello+world"), "hello world");
    }

    #[test]
    fn html_escape_special() {
        assert_eq!(html_escape("<b>\"hi\" & bye</b>"), "&lt;b&gt;&quot;hi&quot; &amp; bye&lt;/b&gt;");
    }

    #[test]
    fn form_urlencoded_parse() {
        let params = parse_form_urlencoded("content=hello+world&name=foo%20bar");
        assert_eq!(params.get("content").unwrap(), "hello world");
        assert_eq!(params.get("name").unwrap(), "foo bar");
    }

    // --- Request parsing ---

    #[test]
    fn parse_simple_request() {
        let req = "GET /hello HTTP/1.0\r\n\r\n";
        let mut reader = BufReader::new(req.as_bytes());
        let (method, path, version) = parse_request_line(&mut reader).unwrap();
        assert_eq!(method, "GET");
        assert_eq!(path, "/hello");
        assert_eq!(version, "HTTP/1.0");
    }

    #[test]
    fn parse_headers_case_insensitive() {
        let input = "Content-Type: text/html\r\nContent-Length: 42\r\n\r\n";
        let mut reader = BufReader::new(input.as_bytes());
        let headers = parse_headers(&mut reader).unwrap();
        assert_eq!(headers.get("content-type").unwrap(), "text/html");
        assert_eq!(headers.get("content-length").unwrap(), "42");
    }

    // --- Multipart parsing ---

    #[test]
    fn extract_boundary_basic() {
        let ct = "multipart/form-data; boundary=----WebKitFormBoundary";
        assert_eq!(extract_boundary(ct).unwrap(), "----WebKitFormBoundary");
    }

    #[test]
    fn extract_boundary_quoted() {
        let ct = "multipart/form-data; boundary=\"abc123\"";
        assert_eq!(extract_boundary(ct).unwrap(), "abc123");
    }

    #[test]
    fn parse_multipart_file() {
        let boundary = "BOUNDARY";
        let body = b"--BOUNDARY\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.txt\"\r\nContent-Type: text/plain\r\n\r\nhello file content\r\n--BOUNDARY--\r\n";
        let (filename, data) = parse_multipart(body, boundary).unwrap();
        assert_eq!(filename, "test.txt");
        assert_eq!(data, b"hello file content");
    }

    #[test]
    fn extract_filename_strips_path() {
        let header = "Content-Disposition: form-data; name=\"file\"; filename=\"C:\\Users\\me\\photo.jpg\"";
        assert_eq!(extract_filename(header).unwrap(), "photo.jpg");
    }

    // --- MIME ---

    #[test]
    fn mime_types() {
        assert_eq!(guess_mime("photo.png"), "image/png");
        assert_eq!(guess_mime("doc.PDF"), "application/pdf");
        assert_eq!(guess_mime("archive.tar.gz"), "application/octet-stream");
        assert_eq!(guess_mime("notes.txt"), "text/plain");
    }

    // --- Integration: full request/response cycle ---

    #[test]
    fn get_index_empty() {
        let store = MemStorage::new();
        let resp = request("GET / HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 200);
        let body = response_body(&resp);
        assert!(body.contains("No pages yet"));
    }

    #[test]
    fn get_index_lists_pages() {
        let store = MemStorage::new();
        store.write_page("alpha", "# Alpha").unwrap();
        store.write_page("beta", "# Beta").unwrap();

        let resp = request("GET / HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 200);
        let body = response_body(&resp);
        assert!(body.contains("alpha"));
        assert!(body.contains("beta"));
    }

    #[test]
    fn get_page_renders_markdown() {
        let store = MemStorage::new();
        store.write_page("test", "**bold text**").unwrap();

        let resp = request("GET /test HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 200);
        let body = response_body(&resp);
        assert!(body.contains("<strong>bold text</strong>"));
    }

    #[test]
    fn get_missing_page_redirects_to_edit() {
        let store = MemStorage::new();
        let resp = request("GET /newpage HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 302);
        assert_eq!(header_value(&resp, "Location").unwrap(), "/newpage/edit");
    }

    #[test]
    fn get_edit_page() {
        let store = MemStorage::new();
        store.write_page("hello", "some content").unwrap();

        let resp = request("GET /hello/edit HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 200);
        let body = response_body(&resp);
        assert!(body.contains("some content"));
        assert!(body.contains("<textarea"));
    }

    #[test]
    fn post_save_creates_page() {
        let store = MemStorage::new();
        let body = "content=hello+world";
        let req = format!(
            "POST /mypage/save HTTP/1.0\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{}",
            body.len(), body
        );
        let resp = request(&req, &store);
        assert_eq!(status_code(&resp), 302);
        assert_eq!(store.read_page("mypage").unwrap().unwrap(), "hello world");
    }

    #[test]
    fn post_delete_removes_page() {
        let store = MemStorage::new();
        store.write_page("gone", "bye").unwrap();

        let req = "POST /gone/delete HTTP/1.0\r\nContent-Length: 0\r\n\r\n";
        let resp = request(req, &store);
        assert_eq!(status_code(&resp), 302);
        assert!(store.read_page("gone").unwrap().is_none());
    }

    #[test]
    fn post_upload_stores_file() {
        let store = MemStorage::new();
        store.write_page("pg", "page").unwrap();

        let boundary = "TESTBOUNDARY";
        let file_body = format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"notes.txt\"\r\nContent-Type: text/plain\r\n\r\nfile contents here\r\n--{b}--\r\n",
            b = boundary
        );
        let req = format!(
            "POST /pg/upload HTTP/1.0\r\nContent-Type: multipart/form-data; boundary={}\r\nContent-Length: {}\r\n\r\n{}",
            boundary, file_body.len(), file_body
        );
        let resp = request(&req, &store);
        assert_eq!(status_code(&resp), 302);
        assert_eq!(
            store.read_file("pg", "notes.txt").unwrap().unwrap(),
            b"file contents here"
        );
    }

    #[test]
    fn get_uploaded_file() {
        let store = MemStorage::new();
        store.write_file("pg", "data.txt", b"the data").unwrap();

        let resp = request("GET /_files/pg/data.txt HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 200);
        assert_eq!(header_value(&resp, "Content-Type").unwrap(), "text/plain");
        let body = response_body(&resp);
        assert_eq!(body, "the data");
    }

    #[test]
    fn bad_page_name_rejected() {
        let store = MemStorage::new();
        let resp = request("GET /hello.world HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 400);

        let resp = request("GET /../etc/passwd HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 400);
    }

    #[test]
    fn create_new_page_redirect() {
        let store = MemStorage::new();
        let resp = request("GET /?new=wiki-page HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 302);
        assert_eq!(header_value(&resp, "Location").unwrap(), "/wiki-page/edit");
    }

    #[test]
    fn method_not_allowed() {
        let store = MemStorage::new();
        let resp = request("PUT /test HTTP/1.0\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 405);
    }

    #[test]
    fn markdown_strips_raw_html() {
        let result = render_markdown("hello <script>alert('xss')</script> world");
        assert!(!result.contains("<script>"));
        assert!(result.contains("hello"));
        assert!(result.contains("world"));
    }

    #[test]
    fn markdown_escaped_html_entities_safe() {
        let result = render_markdown("text &lt;script&gt;alert(1)&lt;/script&gt; end");
        assert!(!result.contains("<script>"));
        assert!(result.contains("&lt;script&gt;"));
    }

    #[test]
    fn markdown_strips_inline_html_tags() {
        let result = render_markdown("before <b>bold</b> after");
        assert!(!result.contains("<b>"));
        assert!(!result.contains("</b>"));
        assert!(result.contains("before"));
        assert!(result.contains("bold"));
        assert!(result.contains("after"));
    }

    #[test]
    fn upload_rejects_bad_filename() {
        let store = MemStorage::new();
        store.write_page("pg", "page").unwrap();

        let boundary = "B";
        let file_body = format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\".hidden\"\r\nContent-Type: text/plain\r\n\r\ndata\r\n--{b}--\r\n",
            b = boundary
        );
        let req = format!(
            "POST /pg/upload HTTP/1.0\r\nContent-Type: multipart/form-data; boundary={}\r\nContent-Length: {}\r\n\r\n{}",
            boundary, file_body.len(), file_body
        );
        let resp = request(&req, &store);
        assert_eq!(status_code(&resp), 400);
    }

    // --- HTTP/1.1 ---

    #[test]
    fn http11_response_version_and_connection_close() {
        let store = MemStorage::new();
        let resp = request("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n", &store);
        let s = String::from_utf8_lossy(&resp);
        assert!(s.starts_with("HTTP/1.1 200"));
        assert!(s.contains("Connection: close"));
    }

    #[test]
    fn http10_no_connection_header() {
        let store = MemStorage::new();
        let resp = request("GET / HTTP/1.0\r\n\r\n", &store);
        let s = String::from_utf8_lossy(&resp);
        assert!(s.starts_with("HTTP/1.0 200"));
        assert!(!s.contains("Connection:"));
    }

    #[test]
    fn http11_missing_host_returns_400() {
        let store = MemStorage::new();
        let resp = request("GET / HTTP/1.1\r\n\r\n", &store);
        assert_eq!(status_code(&resp), 400);
        let body = response_body(&resp);
        assert!(body.contains("Missing Host"));
    }
}
