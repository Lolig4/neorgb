//! A reader for the small subset of Python that OpenRazer's `hardware/*.py` are written in:
//! classes whose bodies are plain `NAME = value` lines.  It exists so the build needs no
//! Python.  Anything outside the subset is an error naming file and line, never skipped:
//! a device whose settings we cannot read must stop the build, not go missing.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    None,
    Str(String),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    /// `re.compile(...)`: only the daemon's file matching uses it
    Regex,
    /// `Class.ATTR`, resolved once all classes are known
    Ref(String, String),
    /// `a + b + ...` of lists and references to lists
    Sum(Vec<Value>),
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub file: String,
    pub line: usize,
    pub bases: Vec<String>,
    pub doc: Option<String>,
    pub attrs: Vec<(String, Value, usize)>,
    /// methods added by `kwargs['additional_methods']` in an `__init__`
    pub extra_methods: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Module {
    /// `from x import Name as Alias`: alias -> name
    pub aliases: HashMap<String, String>,
    pub classes: Vec<Class>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Int(i64),
    Str(String),
    Op(String),
}

struct Logical {
    indent: usize,
    line: usize,
    toks: Vec<Tok>,
}

fn lex(file: &str, src: &str) -> Result<Vec<Logical>, String> {
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut depth) = (0, 1, 0usize);
    let mut out: Vec<Logical> = vec![];
    let mut cur: Option<Logical> = None;
    let err = |line: usize, m: &str| Err(format!("{file}:{line}: {m}"));
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' {
            line += 1;
            i += 1;
            if depth == 0 {
                out.extend(cur.take().filter(|l| !l.toks.is_empty()));
            }
            continue;
        }
        if cur.is_none() && depth == 0 {
            // start of a line: measure the indentation, skip blank and comment-only lines
            let mut n = 0;
            while i < c.len() && c[i] == ' ' {
                n += 1;
                i += 1;
            }
            if i < c.len() && c[i] == '\t' {
                return err(line, "tab indentation is not understood");
            }
            if i >= c.len() || c[i] == '\n' || c[i] == '#' {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            cur = Some(Logical {
                indent: n,
                line,
                toks: vec![],
            });
            continue;
        }
        let l = cur.get_or_insert_with(|| Logical {
            indent: 0,
            line,
            toks: vec![],
        });
        match ch {
            ' ' | '\r' => i += 1,
            '#' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '\\' if c.get(i + 1) == Some(&'\n') => {
                i += 2;
                line += 1;
            }
            '(' | '[' | '{' => {
                depth += 1;
                l.toks.push(Tok::Op(ch.to_string()));
                i += 1;
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                l.toks.push(Tok::Op(ch.to_string()));
                i += 1;
            }
            '"' | '\'' => {
                let (s, next, lines) = lex_string(file, &c, i, false, line)?;
                l.toks.push(Tok::Str(s));
                i = next;
                line += lines;
            }
            _ if ch.is_ascii_alphabetic() || ch == '_' => {
                let start = i;
                while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_') {
                    i += 1;
                }
                let word: String = c[start..i].iter().collect();
                let quote = c.get(i).copied();
                if matches!(quote, Some('"' | '\'')) && matches!(word.as_str(), "r" | "R") {
                    let (s, next, lines) = lex_string(file, &c, i, true, line)?;
                    l.toks.push(Tok::Str(s));
                    i = next;
                    line += lines;
                } else if matches!(quote, Some('"' | '\''))
                    && word.len() <= 2
                    && word.chars().all(|x| "fFbBuUrR".contains(x))
                {
                    // f-strings and bytes are code, not data: read over them, but they are no value
                    let raw = word.contains(['r', 'R']);
                    let (_, next, lines) = lex_string(file, &c, i, raw, line)?;
                    l.toks.push(Tok::Name("<prefixed-string>".into()));
                    i = next;
                    line += lines;
                } else {
                    l.toks.push(Tok::Name(word));
                }
            }
            _ if ch.is_ascii_digit() => {
                let start = i;
                while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_' || c[i] == '.') {
                    i += 1;
                }
                let t: String = c[start..i].iter().filter(|&&x| x != '_').collect();
                let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                    Some(h) => i64::from_str_radix(h, 16),
                    None => t.parse(),
                };
                match v {
                    Ok(v) => l.toks.push(Tok::Int(v)),
                    // function bodies have floats; a class attribute with one fails in the value parser
                    Err(_) if t.parse::<f64>().is_ok() => l.toks.push(Tok::Name("<float>".into())),
                    Err(_) => return err(line, &format!("number `{t}` is not understood")),
                }
            }
            _ => {
                // `==`, `~` and friends only appear in function bodies, which are skipped; at
                // the level of a class body any of them fails the value parser
                l.toks.push(Tok::Op(ch.to_string()));
                i += 1;
            }
        }
    }
    out.extend(cur.take().filter(|l| !l.toks.is_empty()));
    Ok(out)
}

/// Reads the string starting at `c[i]` (a quote); returns the text, the next index and the
/// number of newlines inside.
fn lex_string(
    file: &str,
    c: &[char],
    mut i: usize,
    raw: bool,
    line: usize,
) -> Result<(String, usize, usize), String> {
    let q = c[i];
    let triple = c.get(i + 1) == Some(&q) && c.get(i + 2) == Some(&q);
    i += if triple { 3 } else { 1 };
    let (mut s, mut lines) = (String::new(), 0);
    loop {
        let Some(&ch) = c.get(i) else {
            return Err(format!("{file}:{line}: string is not closed"));
        };
        if ch == q && (!triple || (c.get(i + 1) == Some(&q) && c.get(i + 2) == Some(&q))) {
            i += if triple { 3 } else { 1 };
            return Ok((s, i, lines));
        }
        if ch == '\n' {
            if !triple {
                return Err(format!("{file}:{line}: string is not closed"));
            }
            lines += 1;
        }
        if ch == '\\' && !raw {
            let esc = match c.get(i + 1) {
                Some('\\') => '\\',
                Some('\'') => '\'',
                Some('"') => '"',
                Some('n') => '\n',
                Some('t') => '\t',
                _ => {
                    return Err(format!(
                        "{file}:{}: escape in string is not understood",
                        line + lines
                    ));
                }
            };
            s.push(esc);
            i += 2;
            continue;
        }
        s.push(ch);
        i += 1;
    }
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn op(&mut self, o: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Op(x)) if x == o) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<Value, String> {
        let first = self.atom()?;
        let mut parts = vec![];
        while self.op("+") {
            parts.push(self.atom()?);
        }
        if parts.is_empty() {
            return Ok(first);
        }
        parts.insert(0, first);
        Ok(Value::Sum(parts))
    }

    fn items(&mut self, close: &str) -> Result<(Vec<Value>, bool), String> {
        let (mut v, mut comma) = (vec![], false);
        while !self.op(close) {
            v.push(self.expr()?);
            comma = self.op(",");
            if !comma && !matches!(self.peek(), Some(Tok::Op(x)) if x == close) {
                return Err(format!(
                    "expected `,` or `{close}`, found {:?}",
                    self.peek()
                ));
            }
        }
        Ok((v, comma))
    }

    fn atom(&mut self) -> Result<Value, String> {
        let Some(t) = self.peek().cloned() else {
            return Err("value is missing".into());
        };
        self.i += 1;
        Ok(match t {
            Tok::Int(n) => Value::Int(n),
            Tok::Op(o) if o == "-" => match self.atom()? {
                Value::Int(n) => Value::Int(-n),
                _ => return Err("`-` before something that is not a number".into()),
            },
            Tok::Str(mut s) => {
                while let Some(Tok::Str(more)) = self.peek() {
                    s.push_str(more);
                    self.i += 1;
                }
                Value::Str(s)
            }
            Tok::Op(o) if o == "[" => Value::List(self.items("]")?.0),
            Tok::Op(o) if o == "(" => {
                let (mut v, comma) = self.items(")")?;
                if v.len() == 1 && !comma {
                    v.remove(0)
                } else {
                    Value::Tuple(v)
                }
            }
            Tok::Name(n) => match n.as_str() {
                "True" => Value::Bool(true),
                "False" => Value::Bool(false),
                "None" => Value::None,
                "<float>" => return Err("a decimal number is not understood".into()),
                "<prefixed-string>" => {
                    return Err("an f-string or bytes literal is not understood".into());
                }
                _ => {
                    if !self.op(".") {
                        return Err(format!("name `{n}` alone is not understood"));
                    }
                    let Some(Tok::Name(attr)) = self.peek().cloned() else {
                        return Err(format!("`{n}.` without a name"));
                    };
                    self.i += 1;
                    if n == "re" && attr == "compile" {
                        if !self.op("(") {
                            return Err("`re.compile` without `(`".into());
                        }
                        if !matches!(self.peek(), Some(Tok::Str(_))) {
                            return Err("`re.compile` of something that is not a string".into());
                        }
                        self.items(")")?;
                        Value::Regex
                    } else if matches!(self.peek(), Some(Tok::Op(o)) if o == "(" || o == ".") {
                        return Err(format!("call or chain on `{n}.{attr}` is not understood"));
                    } else {
                        Value::Ref(n, attr)
                    }
                }
            },
            t => return Err(format!("{t:?} is not understood")),
        })
    }
}

fn parse_value(toks: &[Tok]) -> Result<Value, String> {
    let mut p = Parser { t: toks, i: 0 };
    let v = p.expr()?;
    if p.i != toks.len() {
        return Err(format!("unexpected {:?} after the value", toks[p.i]));
    }
    Ok(v)
}

/// The strings of `kwargs['additional_methods'].extend([...])` or `... = [...]`.
fn additional_methods(toks: &[Tok]) -> Vec<String> {
    let Some(at) = toks
        .iter()
        .position(|t| matches!(t, Tok::Str(s) if s == "additional_methods"))
    else {
        return vec![];
    };
    let rest = &toks[at..];
    let Some(open) = rest
        .iter()
        .position(|t| matches!(t, Tok::Op(o) if o == "["))
    else {
        return vec![];
    };
    rest[open + 1..]
        .iter()
        .take_while(|t| !matches!(t, Tok::Op(o) if o == "]"))
        .filter_map(|t| {
            if let Tok::Str(s) = t {
                Some(s.clone())
            } else {
                None
            }
        })
        .collect()
}

/// `strict` for the device files; device_base.py has real code around the two base classes.
pub fn parse_module(file: &str, src: &str, strict: bool) -> Result<Module, String> {
    let lines = lex(file, src)?;
    let mut m = Module::default();
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        let at = |msg: &str| format!("{file}:{}: {msg}", l.line);
        if l.indent != 0 {
            return Err(at("indented line outside of a class"));
        }
        match l.toks.as_slice() {
            [Tok::Name(k), ..] if k == "import" => i += 1,
            [Tok::Name(k), ..] if k == "from" => {
                // `from a.b import X as Y, Z`; the names matter as possible base classes
                if let Some(p) = l
                    .toks
                    .iter()
                    .position(|t| matches!(t, Tok::Name(n) if n == "import"))
                {
                    let mut prev: Option<String> = None;
                    let mut want_alias = false;
                    for t in &l.toks[p + 1..] {
                        match t {
                            Tok::Name(n) if n == "as" => want_alias = true,
                            Tok::Name(n) if want_alias => {
                                m.aliases
                                    .insert(n.clone(), prev.clone().unwrap_or_default());
                                want_alias = false;
                            }
                            Tok::Name(n) => prev = Some(n.clone()),
                            _ => {}
                        }
                    }
                }
                i += 1;
            }
            [Tok::Str(_)] => i += 1,
            [Tok::Name(k), Tok::Name(name), rest @ ..] if k == "class" => {
                let mut c = Class {
                    name: name.clone(),
                    file: file.into(),
                    line: l.line,
                    bases: vec![],
                    doc: None,
                    attrs: vec![],
                    extra_methods: vec![],
                };
                let ok = match rest {
                    [Tok::Op(a), inner @ .., Tok::Op(b), Tok::Op(col)]
                        if a == "(" && b == ")" && col == ":" =>
                    {
                        for t in inner {
                            match t {
                                Tok::Name(n) => c.bases.push(n.clone()),
                                Tok::Op(o) if o == "," => {}
                                _ => {
                                    return Err(at(&format!(
                                        "class {name}: base {t:?} is not understood"
                                    )));
                                }
                            }
                        }
                        true
                    }
                    [Tok::Op(col)] if col == ":" => true,
                    _ => false,
                };
                if !ok {
                    return Err(at(&format!("class {name}: header is not understood")));
                }
                i += 1;
                let body_start = i;
                while i < lines.len() && lines[i].indent > 0 {
                    i += 1;
                }
                let body = &lines[body_start..i];
                let Some(first) = body.first() else {
                    return Err(at(&format!("class {name}: empty body")));
                };
                let bi = first.indent;
                let mut j = 0;
                while j < body.len() {
                    let s = &body[j];
                    let at = |msg: &str| format!("{file}:{}: class {name}: {msg}", s.line);
                    if s.indent != bi {
                        return Err(at("unexpected indentation"));
                    }
                    let mut next = j + 1;
                    while next < body.len() && body[next].indent > bi {
                        next += 1;
                    }
                    match s.toks.as_slice() {
                        [Tok::Str(d)] => {
                            if j == 0 {
                                c.doc = Some(d.clone());
                            }
                        }
                        [Tok::Name(k)] if k == "pass" => {}
                        [Tok::Op(o), ..] if !strict && o == "@" => {}
                        [Tok::Name(k), Tok::Name(f), ..] if k == "def" => {
                            if strict
                                && !matches!(
                                    f.as_str(),
                                    "__init__" | "_close" | "_suspend_device" | "_resume_device"
                                )
                            {
                                return Err(at(&format!(
                                    "function `{f}` is not known to change nothing the build reads"
                                )));
                            }
                            for b in &body[j + 1..next] {
                                c.extra_methods.extend(additional_methods(&b.toks));
                            }
                        }
                        [Tok::Name(a), rest @ ..] => {
                            // `NAME = value`, `NAME: annotation = value` or `NAME: annotation`
                            let eq = rest
                                .iter()
                                .position(|t| matches!(t, Tok::Op(o) if o == "="));
                            match (rest.first(), eq) {
                                (Some(Tok::Op(o)), Some(e)) if o == ":" || e == 0 => {
                                    let v = parse_value(&rest[e + 1..])
                                        .map_err(|m| at(&format!("{a}: {m}")))?;
                                    c.attrs.push((a.clone(), v, s.line));
                                }
                                (Some(Tok::Op(o)), None) if o == ":" => {}
                                _ => {
                                    return Err(at(&format!(
                                        "statement starting with `{a}` is not understood"
                                    )));
                                }
                            }
                        }
                        _ => return Err(at("statement is not understood")),
                    }
                    j = next;
                }
                c.extra_methods.dedup();
                m.classes.push(c);
            }
            _ => return Err(format!("{file}:{}: statement is not understood", l.line)),
        }
    }
    Ok(m)
}

/// The attributes the daemon reads off a device class.  Anything else in a class body stops
/// the build: it might be a setting we would then drop.
pub const KNOWN: &[&str] = &[
    "OBJECT_PATH",
    "METHODS",
    "EVENT_FILE_REGEX",
    "USB_VID",
    "USB_PID",
    "HAS_MATRIX",
    "DEDICATED_MACRO_KEYS",
    "MATRIX_DIMS",
    "POLL_RATES",
    "DPI_MAX",
    "DRIVER_MODE",
    "WAVE_DIRS",
    "ZONES",
    "DEVICE_IMAGE",
    "AVAILABLE_DPI",
    "NUM_CHANNELS",
    "SIDETONE_MAX",
];

pub struct Resolved {
    pub class: Class,
    pub attrs: HashMap<String, Value>,
    pub extra_methods: Vec<String>,
}

/// `roots` are the classes of device_base.py (parsed too): the end of every chain.
pub fn resolve(modules: &[Module], roots: &[&str]) -> Result<Vec<Resolved>, String> {
    let mut by_name: HashMap<&str, (&Class, &Module)> = HashMap::new();
    for m in modules {
        for c in &m.classes {
            if let Some((o, _)) = by_name.insert(&c.name, (c, m)) {
                return Err(format!(
                    "{}:{}: class {} is also in {}",
                    c.file, c.line, c.name, o.file
                ));
            }
        }
    }
    fn chain<'a>(
        name: &str,
        from: &Class,
        by_name: &HashMap<&'a str, (&'a Class, &'a Module)>,
        module: &Module,
        depth: usize,
    ) -> Result<(HashMap<String, Value>, Vec<String>), String> {
        let fail = |m: String| format!("{}:{}: class {}: {m}", from.file, from.line, from.name);
        if depth > 16 {
            return Err(fail("inheritance is too deep".into()));
        }
        let real = module.aliases.get(name).map(String::as_str).unwrap_or(name);
        let &(c, cm) = by_name
            .get(real)
            .ok_or_else(|| fail(format!("base `{name}` is not known")))?;
        let (mut attrs, mut extra) = (HashMap::new(), vec![]);
        match c.bases.as_slice() {
            [] => {}
            [b] => {
                // bases of the roots (DBusService) are outside what we read
                match chain(b, c, by_name, cm, depth + 1) {
                    Ok((a, e)) => {
                        attrs = a;
                        extra = e;
                    }
                    Err(e) if c.file.ends_with("device_base.py") => {
                        let _ = e;
                    }
                    Err(e) => return Err(e),
                }
            }
            _ => return Err(fail("several base classes are not understood".into())),
        }
        for (k, v, line) in &c.attrs {
            if !KNOWN.contains(&k.as_str()) {
                return Err(format!(
                    "{}:{line}: class {}: attribute `{k}` is not known to the build",
                    c.file, c.name
                ));
            }
            let one = |v: &Value| -> Result<Value, String> {
                match v {
                    Value::Ref(cls, a) => {
                        let (ra, _) = chain(cls, c, by_name, cm, depth + 1)?;
                        ra.get(a).cloned().ok_or_else(|| {
                            format!(
                                "{}:{line}: class {}: `{cls}.{a}` has no value",
                                c.file, c.name
                            )
                        })
                    }
                    v => Ok(v.clone()),
                }
            };
            let v = match v {
                Value::Sum(parts) => {
                    let mut all = vec![];
                    for p in parts {
                        match one(p)? {
                            Value::List(l) => all.extend(l),
                            other => {
                                return Err(format!(
                                    "{}:{line}: class {}: `+` of {other:?}, which is not a list",
                                    c.file, c.name
                                ));
                            }
                        }
                    }
                    Value::List(all)
                }
                v => one(v)?,
            };
            attrs.insert(k.clone(), v);
        }
        extra.extend(c.extra_methods.iter().cloned());
        Ok((attrs, extra))
    }
    let mut out = vec![];
    for m in modules {
        for c in &m.classes {
            if roots.contains(&c.name.as_str()) || c.name.starts_with('_') {
                continue;
            }
            let (attrs, extra_methods) = chain(&c.name, c, &by_name, m, 0)?;
            out.push(Resolved {
                class: c.clone(),
                attrs,
                extra_methods,
            });
        }
    }
    Ok(out)
}
