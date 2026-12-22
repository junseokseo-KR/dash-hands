//! Android starts services, receivers and providers by class name, so an APK needs a little bytecode.
//! This writes it: each class only loads the native library and declares methods that live in Rust.

use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet};

/// A class whose methods are all implemented in Rust. Names are descriptors, like `Landroid/app/Service;`.
pub struct Class {
    pub name: &'static str,
    pub parent: &'static str,
    pub interfaces: &'static [&'static str],
    /// Name, parameter descriptors and return descriptor. One called `main` is static.
    pub methods: &'static [(&'static str, &'static [&'static str], &'static str)],
}

type Proto = (String, Vec<String>);
type Method = (String, String, Proto);

const PUBLIC: u32 = 0x1;
const STATIC: u32 = 0x8;
const NATIVE: u32 = 0x100;
const CONSTRUCTOR: u32 = 0x10000;
const NONE: u32 = u32::MAX;

fn shorty((result, params): &Proto) -> String {
    std::iter::once(result).chain(params)
        .map(|t| if t.starts_with('[') { 'L' } else { t.chars().next().unwrap() }).collect()
}

fn uleb(out: &mut Vec<u8>, mut value: u32) {
    while value > 0x7f {
        out.push(value as u8 & 0x7f | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

struct Data {
    base: usize,
    bytes: Vec<u8>,
    /// Kind, count and offset of each run of items, in file order.
    map: Vec<(u16, u32, u32)>,
}

impl Data {
    fn align(&mut self) { while (self.base + self.bytes.len()) % 4 != 0 { self.bytes.push(0) } }
    fn at(&self) -> u32 { (self.base + self.bytes.len()) as u32 }
    fn item(&mut self, kind: u16) -> u32 {
        let at = self.at();
        match self.map.last_mut() {
            Some(last) if last.0 == kind => last.1 += 1,
            _ => self.map.push((kind, 1, at)),
        }
        at
    }
    fn u16(&mut self, v: u16) { self.bytes.extend(v.to_le_bytes()) }
    fn u32(&mut self, v: u32) { self.bytes.extend(v.to_le_bytes()) }
}

/// Builds `classes.dex`. Creating any of the classes loads `lib<library>.so`.
pub fn build(library: &str, classes: &[Class]) -> Vec<u8> {
    let void = || ("V".to_string(), Vec::new());
    let load: Method = ("Ljava/lang/System;".into(), "loadLibrary".into(), ("V".into(), vec!["Ljava/lang/String;".into()]));
    let init = |class: &str| -> Method { (class.into(), "<init>".into(), void()) };
    let clinit = |class: &str| -> Method { (class.into(), "<clinit>".into(), void()) };
    let native = |class: &Class, m: &(&str, &[&str], &str)| -> Method {
        (class.name.into(), m.0.into(), (m.2.into(), m.1.iter().map(|p| p.to_string()).collect()))
    };

    let mut methods = vec![load.clone()];
    for class in classes {
        methods.extend([init(class.name), clinit(class.name), init(class.parent)]);
        methods.extend(class.methods.iter().map(|m| native(class, m)));
    }

    // Every table is sorted, and later tables refer to earlier ones by index.
    let mut types = BTreeSet::new();
    let mut strings = BTreeSet::from([library.to_string()]);
    for (class, name, proto) in &methods {
        types.extend([class.clone(), proto.0.clone()]);
        types.extend(proto.1.iter().cloned());
        strings.extend([name.clone(), shorty(proto)]);
    }
    for class in classes { types.extend(class.interfaces.iter().map(|i| i.to_string())) }
    strings.extend(types.iter().cloned());
    assert!(strings.iter().all(|s| s.is_ascii() && s.len() < 128), "names must be short ASCII");
    let index = |all: &BTreeSet<String>| -> BTreeMap<String, u32> {
        all.iter().enumerate().map(|(i, s)| (s.clone(), i as u32)).collect()
    };
    let (string_at, type_at) = (index(&strings), index(&types));

    let mut protos: Vec<Proto> = methods.iter().map(|m| m.2.clone()).collect();
    protos.sort_by_key(|p| (type_at[&p.0], p.1.iter().map(|t| type_at[t]).collect::<Vec<_>>()));
    protos.dedup();
    let proto_at = |p: &Proto| protos.iter().position(|q| q == p).unwrap() as u32;
    methods.sort_by_key(|m| (type_at[&m.0], string_at[&m.1], proto_at(&m.2)));
    methods.dedup();
    let method_at = |m: &Method| methods.iter().position(|n| n == m).unwrap() as u32;

    let string_ids = 0x70;
    let type_ids = string_ids + 4 * strings.len();
    let proto_ids = type_ids + 4 * types.len();
    let method_ids = proto_ids + 12 * protos.len();
    let class_defs = method_ids + 8 * methods.len();
    let base = class_defs + 32 * classes.len();
    let mut data = Data { base, bytes: Vec::new(), map: Vec::new() };

    let mut lists: BTreeMap<Vec<String>, u32> = BTreeMap::new();
    let wanted = protos.iter().map(|p| p.1.clone())
        .chain(classes.iter().map(|c| c.interfaces.iter().map(|i| i.to_string()).collect()));
    for list in wanted {
        if list.is_empty() || lists.contains_key(&list) { continue }
        data.align();
        let at = data.item(0x1001);
        data.u32(list.len() as u32);
        for t in &list { data.u16(type_at[t] as u16) }
        lists.insert(list, at);
    }
    let list_at = |list: &[String]| lists.get(list).copied().unwrap_or(0);

    let code = |data: &mut Data, registers: u16, ins: u16, words: &[u16]| {
        data.align();
        let at = data.item(0x2001);
        for v in [registers, ins, 1, 0] { data.u16(v) }
        data.u32(0);
        data.u32(words.len() as u32);
        for w in words { data.u16(*w) }
        at
    };
    let bodies: Vec<(u32, u32)> = classes.iter().map(|class| {
        // super.<init>(); return
        let make = code(&mut data, 1, 1, &[0x1070, method_at(&init(class.parent)) as u16, 0, 0x000e]);
        // System.loadLibrary(library); return
        let first = code(&mut data, 1, 0, &[0x001a, string_at[library] as u16, 0x1071, method_at(&load) as u16, 0, 0x000e]);
        (make, first)
    }).collect();

    let texts: Vec<u32> = strings.iter().map(|s| {
        let at = data.item(0x2002);
        data.bytes.push(s.len() as u8);
        data.bytes.extend(s.as_bytes());
        data.bytes.push(0);
        at
    }).collect();

    let contents: Vec<u32> = classes.iter().zip(&bodies).map(|(class, (make, first))| {
        let at = data.item(0x2000);
        let mut direct = vec![(method_at(&init(class.name)), PUBLIC | CONSTRUCTOR, *make),
            (method_at(&clinit(class.name)), STATIC | CONSTRUCTOR, *first)];
        direct.extend(class.methods.iter().filter(|m| m.0 == "main").map(|m| (method_at(&native(class, m)), PUBLIC | STATIC | NATIVE, 0)));
        direct.sort();
        let mut own: Vec<_> = class.methods.iter().filter(|m| m.0 != "main").map(|m| (method_at(&native(class, m)), PUBLIC | NATIVE, 0)).collect();
        own.sort();
        for count in [0, 0, direct.len(), own.len()] { uleb(&mut data.bytes, count as u32) }
        for group in [&direct[..], &own[..]] {
            let mut last = 0;
            for (method, access, code) in group {
                for v in [method - last, *access, *code] { uleb(&mut data.bytes, v) }
                last = *method;
            }
        }
        at
    }).collect();

    data.align();
    let map_at = data.item(0x1000);
    let mut map = vec![(0u16, 1u32, 0u32)];
    for (kind, count, at) in [(1, strings.len(), string_ids), (2, types.len(), type_ids), (3, protos.len(), proto_ids),
        (5, methods.len(), method_ids), (6, classes.len(), class_defs)] { map.push((kind, count as u32, at as u32)) }
    map.extend(data.map.clone());
    data.u32(map.len() as u32);
    for (kind, count, at) in map {
        data.u16(kind);
        data.u16(0);
        data.u32(count);
        data.u32(at);
    }

    let mut ids = Vec::new();
    let mut put = |v: u32| ids.extend(v.to_le_bytes());
    texts.iter().for_each(|t| put(*t));
    types.iter().for_each(|t| put(string_at[t]));
    for p in &protos { [string_at[&shorty(p)], type_at[&p.0], list_at(&p.1)].into_iter().for_each(&mut put) }
    for m in &methods { [type_at[&m.0] | proto_at(&m.2) << 16, string_at[&m.1]].into_iter().for_each(&mut put) }
    for (class, content) in classes.iter().zip(&contents) {
        let interfaces: Vec<String> = class.interfaces.iter().map(|i| i.to_string()).collect();
        [type_at[class.name], PUBLIC, type_at[class.parent], list_at(&interfaces), NONE, 0, *content, 0]
            .into_iter().for_each(&mut put);
    }

    let size = (base + data.bytes.len()) as u32;
    let mut rest = Vec::new();
    let mut put = |v: u32| rest.extend(v.to_le_bytes());
    [size, 0x70, 0x12345678, 0, 0, map_at].into_iter().for_each(&mut put);
    for (count, at) in [(strings.len(), string_ids), (types.len(), type_ids), (protos.len(), proto_ids), (0, 0),
        (methods.len(), method_ids), (classes.len(), class_defs), (data.bytes.len(), base)] {
        put(count as u32);
        put(at as u32);
    }
    rest.extend(ids);
    rest.extend(data.bytes);
    let mut signed = Sha1::digest(&rest).to_vec();
    signed.extend(rest);
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &signed { a = (a + *byte as u32) % 65521; b = (b + a) % 65521 }
    let mut file = b"dex\n035\0".to_vec();
    file.extend((b << 16 | a).to_le_bytes());
    file.extend(signed);
    file
}
