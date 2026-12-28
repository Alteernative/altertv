use crate::import::fetch::{Fetch, Resource, SourceAddr};
use crate::names::{clean_group, clean_vod, episode_title, search_norm};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;

pub const ITEMS_TTL: i64 = 26 * 3600;
pub const INFO_TTL: i64 = 24 * 3600;
pub const WATCHED_AT: f64 = 0.9;
pub const KEEP_WATCHED_BELOW: f64 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Series,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Kind, String> {
        match s {
            "movie" => Ok(Kind::Movie),
            "series" => Ok(Kind::Series),
            _ => Err(format!("unknown kind {s}")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Series => "series",
        }
    }
    fn categories(self) -> Resource {
        match self {
            Kind::Movie => Resource::VodCategories,
            Kind::Series => Resource::SeriesCategories,
        }
    }
    fn list(self, cat: i64) -> Resource {
        match self {
            Kind::Movie => Resource::VodStreams(cat),
            Kind::Series => Resource::SeriesList(cat),
        }
    }
    fn info(self, id: i64) -> Resource {
        match self {
            Kind::Movie => Resource::VodInfo(id),
            Kind::Series => Resource::SeriesInfo(id),
        }
    }
}

fn num(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

fn float(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn first_text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| text(v.get(*k)))
}

fn image(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Array(a) => a.iter().find_map(|x| text(Some(x))),
        x => text(Some(x)),
    }
    .filter(|u| u.starts_with("http"))
}

fn object(v: Option<&Value>) -> Value {
    match v {
        Some(o @ Value::Object(_)) => o.clone(),
        _ => Value::Object(Default::default()),
    }
}

fn read(fetch: &dyn Fetch, src: &SourceAddr, what: Resource) -> Result<Value, String> {
    let r = fetch.open(src, what)?;
    serde_json::from_reader(r).map_err(|e| format!("{what:?}: {e}"))
}

pub fn fetch_categories(fetch: &dyn Fetch, src: &SourceAddr, kind: Kind) -> Result<Vec<(i64, String)>, String> {
    let v = read(fetch, src, kind.categories())?;
    let a = v.as_array().ok_or_else(|| format!("the {} categories from the provider are not a list", kind.as_str()))?;
    Ok(a.iter().filter_map(|g| Some((num(g.get("category_id"))?, text(g.get("category_name"))?))).collect())
}

pub fn has_categories(c: &Connection, source_id: i64, kind: Kind) -> rusqlite::Result<bool> {
    c.query_row("SELECT EXISTS(SELECT 1 FROM vod_categories WHERE source_id=? AND kind=?)", params![source_id, kind.as_str()], |r| r.get(0))
}

pub fn write_categories(c: &Connection, source_id: i64, kind: Kind, cats: &[(i64, String)]) -> rusqlite::Result<()> {
    let keep: Vec<String> = cats.iter().map(|(id, _)| id.to_string()).collect();
    let tx = c.unchecked_transaction()?;
    tx.execute(
        &format!(
            "DELETE FROM vod_categories WHERE source_id=? AND kind=? AND ext_id NOT IN ({})",
            if keep.is_empty() { "NULL".to_string() } else { keep.join(",") }
        ),
        params![source_id, kind.as_str()],
    )?;
    {
        let mut st = tx.prepare(
            "INSERT INTO vod_categories(source_id, kind, ext_id, name, dn, cc, sort) VALUES(?,?,?,?,?,?,?)
             ON CONFLICT(source_id, kind, ext_id) DO UPDATE SET name=excluded.name, dn=excluded.dn, cc=excluded.cc, sort=excluded.sort",
        )?;
        for (i, (id, name)) in cats.iter().enumerate() {
            let (cc, dn) = clean_group(name);
            st.execute(params![source_id, kind.as_str(), id, name, dn, cc, i as i64])?;
        }
    }
    tx.commit()
}

pub struct NewItem {
    ext_id: i64,
    name: String,
    poster: Option<String>,
    rating: Option<f64>,
    added: Option<i64>,
    ext: Option<String>,
    genre: Option<String>,
    plot: Option<String>,
}

pub fn parse_items(kind: Kind, v: &Value) -> Result<Vec<NewItem>, String> {
    let a = v.as_array().ok_or_else(|| format!("the {} list from the provider is not a list", kind.as_str()))?;
    Ok(a.iter()
        .filter_map(|x| {
            let ext_id = match kind {
                Kind::Movie => num(x.get("stream_id"))?,
                Kind::Series => num(x.get("series_id"))?,
            };
            Some(NewItem {
                ext_id,
                name: text(x.get("name")).unwrap_or_else(|| format!("#{ext_id}")),
                poster: image(x.get("stream_icon")).or_else(|| image(x.get("cover"))),
                rating: float(x.get("rating")).filter(|r| *r > 0.0),
                added: num(x.get("added")).or_else(|| num(x.get("last_modified"))),
                ext: text(x.get("container_extension")),
                genre: text(x.get("genre")),
                plot: text(x.get("plot")),
            })
        })
        .collect())
}

pub fn fetch_items(fetch: &dyn Fetch, src: &SourceAddr, kind: Kind, cat: i64) -> Result<Vec<NewItem>, String> {
    parse_items(kind, &read(fetch, src, kind.list(cat))?)
}

const INSERT_ITEM: &str = "INSERT INTO vod(source_id, kind, ext_id, cat, name, title, year, quality, cc, poster, rating, added, ext, genre, plot, nn, sort)
     VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)";

fn insert_item(st: &mut rusqlite::Statement, source_id: i64, kind: Kind, cat: i64, it: &NewItem, sort: i64) -> rusqlite::Result<()> {
    let n = clean_vod(&it.name);
    st.execute(params![
        source_id,
        kind.as_str(),
        it.ext_id,
        cat,
        it.name,
        n.title,
        n.year,
        n.quality,
        n.cc,
        it.poster,
        it.rating,
        it.added,
        it.ext,
        it.genre,
        it.plot,
        search_norm(&n.title),
        sort
    ])?;
    Ok(())
}

pub fn write_items(c: &mut Connection, source_id: i64, kind: Kind, cat: i64, items: &[NewItem]) -> rusqlite::Result<()> {
    let _turn = crate::db::write_turn();
    let tx = c.transaction()?;
    tx.execute("DELETE FROM vod WHERE source_id=? AND kind=? AND cat=?", params![source_id, kind.as_str(), cat])?;
    {
        let mut st = tx.prepare(INSERT_ITEM)?;
        for (i, it) in items.iter().enumerate() {
            insert_item(&mut st, source_id, kind, cat, it, i as i64)?;
        }
    }
    tx.execute(
        "UPDATE vod_categories SET fetched=unixepoch(), items=? WHERE source_id=? AND kind=? AND ext_id=?",
        params![items.len() as i64, source_id, kind.as_str(), cat],
    )?;
    tx.commit()
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub source_id: i64,
    pub id: i64,
    pub name: String,
    pub dn: String,
    pub cc: String,
    pub items: Option<i64>,
    pub fetched: Option<i64>,
}

#[derive(serde::Deserialize)]
struct RawItem {
    stream_id: Option<Value>,
    series_id: Option<Value>,
    category_id: Option<Value>,
    name: Option<Value>,
    stream_icon: Option<Value>,
    cover: Option<Value>,
    rating: Option<Value>,
    added: Option<Value>,
    last_modified: Option<Value>,
    container_extension: Option<Value>,
    genre: Option<Value>,
    plot: Option<Value>,
}

pub fn fetch_all(fetch: &dyn Fetch, src: &SourceAddr, kind: Kind) -> Result<Vec<(i64, NewItem)>, String> {
    let what = match kind {
        Kind::Movie => Resource::VodStreamsAll,
        Kind::Series => Resource::SeriesListAll,
    };
    let r = fetch.open(src, what)?;
    let raw: Vec<RawItem> = serde_json::from_reader(std::io::BufReader::new(r)).map_err(|e| format!("{what:?}: {e}"))?;
    Ok(raw
        .into_iter()
        .filter_map(|x| {
            let ext_id = match kind {
                Kind::Movie => num(x.stream_id.as_ref())?,
                Kind::Series => num(x.series_id.as_ref())?,
            };
            let cat = num(x.category_id.as_ref())?;
            Some((
                cat,
                NewItem {
                    ext_id,
                    name: text(x.name.as_ref()).unwrap_or_else(|| format!("#{ext_id}")),
                    poster: image(x.stream_icon.as_ref()).or_else(|| image(x.cover.as_ref())),
                    rating: float(x.rating.as_ref()).filter(|r| *r > 0.0),
                    added: num(x.added.as_ref()).or_else(|| num(x.last_modified.as_ref())),
                    ext: text(x.container_extension.as_ref()),
                    genre: text(x.genre.as_ref()),
                    plot: text(x.plot.as_ref()),
                },
            ))
        })
        .collect())
}

pub fn write_all(c: &mut Connection, source_id: i64, kind: Kind, items: &[(i64, NewItem)]) -> rusqlite::Result<usize> {
    let _turn = crate::db::write_turn();
    let tx = c.transaction()?;
    tx.execute("DELETE FROM vod WHERE source_id=? AND kind=?", params![source_id, kind.as_str()])?;
    let mut counts: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    {
        let mut st = tx.prepare(INSERT_ITEM)?;
        for (cat, it) in items {
            let n = counts.entry(*cat).or_insert(0);
            insert_item(&mut st, source_id, kind, *cat, it, *n)?;
            *n += 1;
        }
    }
    tx.execute(
        "UPDATE vod_categories SET fetched=unixepoch(), items=0 WHERE source_id=? AND kind=?",
        params![source_id, kind.as_str()],
    )?;
    {
        let mut st = tx.prepare("UPDATE vod_categories SET items=? WHERE source_id=? AND kind=? AND ext_id=?")?;
        for (cat, n) in &counts {
            st.execute(params![n, source_id, kind.as_str(), cat])?;
        }
    }
    tx.commit()?;
    Ok(items.len())
}

pub fn categories(c: &Connection, kind: Kind) -> rusqlite::Result<Vec<Category>> {
    let mut st = c.prepare(
        "SELECT source_id, ext_id, name, dn, cc, items, fetched FROM vod_categories WHERE kind=? ORDER BY source_id, sort",
    )?;
    let v = st
        .query_map([kind.as_str()], |r| {
            Ok(Category {
                source_id: r.get(0)?,
                id: r.get(1)?,
                name: r.get(2)?,
                dn: r.get(3)?,
                cc: r.get(4)?,
                items: r.get(5)?,
                fetched: r.get(6)?,
            })
        })?
        .collect();
    v
}

pub fn category_fetched(c: &Connection, source_id: i64, kind: Kind, cat: i64) -> rusqlite::Result<Option<i64>> {
    c.query_row(
        "SELECT fetched FROM vod_categories WHERE source_id=? AND kind=? AND ext_id=?",
        params![source_id, kind.as_str(), cat],
        |r| r.get(0),
    )
    .optional()
    .map(Option::flatten)
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub source_id: i64,
    pub kind: String,
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub quality: String,
    pub cc: String,
    pub poster: Option<String>,
    pub rating: Option<f64>,
    pub added: Option<i64>,
    pub ext: Option<String>,
    pub genre: Option<String>,
    pub progress: Option<f64>,
    pub watched: bool,
}

const ITEM_COLS: &str = "v.source_id, v.kind, v.ext_id, v.title, v.year, v.quality, v.cc, v.poster, v.rating, v.added, v.ext, v.genre,
   (SELECT CASE WHEN p.dur > 0 THEN p.pos / p.dur END FROM progress p WHERE p.source_id=v.source_id AND p.kind=v.kind AND p.ext_id=v.ext_id),
   coalesce((SELECT p.watched FROM progress p WHERE p.source_id=v.source_id AND p.kind=v.kind AND p.ext_id=v.ext_id), 0)";

fn item_row(r: &rusqlite::Row) -> rusqlite::Result<Item> {
    Ok(Item {
        source_id: r.get(0)?,
        kind: r.get(1)?,
        id: r.get(2)?,
        title: r.get(3)?,
        year: r.get(4)?,
        quality: r.get(5)?,
        cc: r.get(6)?,
        poster: r.get(7)?,
        rating: r.get(8)?,
        added: r.get(9)?,
        ext: r.get(10)?,
        genre: r.get(11)?,
        progress: r.get(12)?,
        watched: r.get::<_, i64>(13)? != 0,
    })
}

pub fn items(c: &Connection, source_id: i64, kind: Kind, cat: i64, sort: &str) -> rusqlite::Result<Vec<Item>> {
    let order = match sort {
        "added" => "v.added DESC NULLS LAST, v.sort",
        "title" => "v.title COLLATE NOCASE, v.sort",
        "rating" => "v.rating DESC NULLS LAST, v.sort",
        "year" => "v.year DESC NULLS LAST, v.sort",
        _ => "v.sort",
    };
    let mut st = c.prepare(&format!(
        "SELECT {ITEM_COLS} FROM vod v WHERE v.source_id=? AND v.kind=? AND v.cat=? ORDER BY {order}"
    ))?;
    let v = st.query_map(params![source_id, kind.as_str(), cat], item_row)?.collect();
    v
}

pub fn search(c: &Connection, q: &str, limit: i64) -> rusqlite::Result<Vec<Item>> {
    let n = search_norm(q);
    if n.chars().count() < 2 {
        return Ok(vec![]);
    }
    let like = format!("%{}%", n.replace(['%', '_'], ""));
    let mut st = c.prepare(&format!(
        "SELECT {ITEM_COLS} FROM vod v WHERE v.nn LIKE ? GROUP BY v.source_id, v.kind, v.ext_id
         ORDER BY (v.nn = ?) DESC, (v.nn LIKE ?) DESC, v.added DESC LIMIT ?"
    ))?;
    let v = st.query_map(params![like, n, format!("{n}%"), limit], item_row)?.collect();
    v
}

pub fn cached_info(c: &Connection, source_id: i64, kind: Kind, id: i64) -> rusqlite::Result<Option<(i64, String)>> {
    c.query_row(
        "SELECT fetched, json FROM vod_info WHERE source_id=? AND kind=? AND ext_id=?",
        params![source_id, kind.as_str(), id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

pub fn fetch_info(fetch: &dyn Fetch, src: &SourceAddr, kind: Kind, id: i64) -> Result<Value, String> {
    read(fetch, src, kind.info(id))
}

pub fn store_info(c: &Connection, source_id: i64, kind: Kind, id: i64, v: &Value) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO vod_info(source_id, kind, ext_id, fetched, json) VALUES(?,?,?,unixepoch(),?)
         ON CONFLICT(source_id, kind, ext_id) DO UPDATE SET fetched=excluded.fetched, json=excluded.json",
        params![source_id, kind.as_str(), id, v.to_string()],
    )?;
    Ok(())
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tech {
    pub vcodec: Option<String>,
    pub profile: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub hdr: Option<String>,
    pub stereo: Option<String>,
    pub acodec: Option<String>,
    pub channels: Option<String>,
    pub alang: Option<String>,
    pub kbps: Option<i64>,
}

fn tech(info: &Value) -> Option<Tech> {
    let v = object(info.get("video"));
    let a = object(info.get("audio"));
    let vt = object(v.get("tags"));
    let at = object(a.get("tags"));
    let hdr = match text(v.get("color_transfer")).as_deref() {
        Some("smpte2084") => Some("HDR10".to_string()),
        Some("arib-std-b67") => Some("HLG".into()),
        _ => None,
    };
    let stereo = match text(vt.get("stereo_mode")).as_deref() {
        Some("left_right") | Some("right_left") => Some("3D SBS".to_string()),
        Some("top_bottom") | Some("bottom_top") => Some("3D TAB".into()),
        _ => None,
    };
    let channels = text(a.get("channel_layout"))
        .map(|l| l.split('(').next().unwrap_or(&l).to_string())
        .or_else(|| {
            num(a.get("channels")).map(|n| match n {
                1 => "1.0".to_string(),
                2 => "2.0".into(),
                6 => "5.1".into(),
                8 => "7.1".into(),
                n => format!("{n}ch"),
            })
        });
    let t = Tech {
        vcodec: text(v.get("codec_name")),
        profile: text(v.get("profile")),
        width: num(v.get("width")),
        height: num(v.get("height")),
        hdr,
        stereo,
        acodec: text(a.get("codec_name")),
        channels,
        alang: text(at.get("language")),
        kbps: num(info.get("bitrate")).filter(|b| *b > 0),
    };
    (t != Tech::default()).then_some(t)
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Resume {
    pub pos: f64,
    pub dur: f64,
    pub watched: bool,
}

pub fn resume(c: &Connection, source_id: i64, kind: &str, id: i64) -> rusqlite::Result<Option<Resume>> {
    c.query_row(
        "SELECT pos, dur, watched FROM progress WHERE source_id=? AND kind=? AND ext_id=?",
        params![source_id, kind, id],
        |r| Ok(Resume { pos: r.get(0)?, dur: r.get(1)?, watched: r.get::<_, i64>(2)? != 0 }),
    )
    .optional()
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MovieDetail {
    pub source_id: i64,
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub quality: String,
    pub cc: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub plot: Option<String>,
    pub genre: Option<String>,
    pub cast: Option<String>,
    pub director: Option<String>,
    pub country: Option<String>,
    pub rating: Option<f64>,
    pub duration: Option<i64>,
    pub trailer: Option<String>,
    pub ext: String,
    pub tech: Option<Tech>,
    pub resume: Option<Resume>,
    pub note: Option<String>,
}

pub fn movie_from_list(c: &Connection, source_id: i64, id: i64, note: String) -> rusqlite::Result<Option<MovieDetail>> {
    c.query_row(
        "SELECT title, year, quality, cc, poster, rating, genre, plot, coalesce(ext, 'mp4') FROM vod
         WHERE source_id=? AND kind='movie' AND ext_id=? LIMIT 1",
        params![source_id, id],
        |r| {
            Ok(MovieDetail {
                source_id,
                id,
                title: r.get(0)?,
                year: r.get(1)?,
                quality: r.get(2)?,
                cc: r.get(3)?,
                poster: r.get(4)?,
                backdrop: None,
                plot: r.get(7)?,
                genre: r.get(6)?,
                cast: None,
                director: None,
                country: None,
                rating: r.get(5)?,
                duration: None,
                trailer: None,
                ext: r.get(8)?,
                tech: None,
                resume: None,
                note: Some(note.clone()),
            })
        },
    )
    .optional()
}

pub fn movie_detail(source_id: i64, id: i64, v: &Value) -> MovieDetail {
    let info = object(v.get("info"));
    let data = object(v.get("movie_data"));
    let name = first_text(&data, &["name"]).or_else(|| first_text(&info, &["name", "o_name"])).unwrap_or_default();
    let n = clean_vod(&name);
    let year = n.year.or_else(|| text(info.get("releasedate")).and_then(|d| d.get(..4)?.parse().ok()));
    MovieDetail {
        source_id,
        id,
        title: n.title,
        year,
        quality: n.quality,
        cc: n.cc,
        poster: image(info.get("cover_big")).or_else(|| image(info.get("movie_image"))),
        backdrop: image(info.get("backdrop_path")),
        plot: first_text(&info, &["plot", "description"]),
        genre: text(info.get("genre")),
        cast: first_text(&info, &["cast", "actors"]),
        director: text(info.get("director")),
        country: text(info.get("country")),
        rating: float(info.get("rating")).filter(|r| *r > 0.0),
        duration: num(info.get("duration_secs")).or_else(|| num(info.get("episode_run_time")).map(|m| m * 60)).filter(|d| *d > 0),
        trailer: text(info.get("youtube_trailer")),
        ext: text(data.get("container_extension")).unwrap_or_else(|| "mp4".into()),
        tech: tech(&info),
        resume: None,
        note: None,
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub id: i64,
    pub season: i64,
    pub num: i64,
    pub title: String,
    pub plot: Option<String>,
    pub duration: Option<i64>,
    pub still: Option<String>,
    pub aired: Option<String>,
    pub ext: String,
    pub tech: Option<Tech>,
    pub resume: Option<Resume>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Season {
    pub num: i64,
    pub name: String,
    pub cover: Option<String>,
    pub episodes: Vec<Episode>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SeriesDetail {
    pub source_id: i64,
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub quality: String,
    pub cc: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub plot: Option<String>,
    pub genre: Option<String>,
    pub cast: Option<String>,
    pub director: Option<String>,
    pub rating: Option<f64>,
    pub trailer: Option<String>,
    pub seasons: Vec<Season>,
}

fn episode(e: &Value, season_key: i64) -> Option<Episode> {
    let info = object(e.get("info"));
    let id = num(e.get("id"))?;
    let raw = text(e.get("title")).unwrap_or_default();
    let (se, title) = episode_title(&raw);
    let season = num(e.get("season")).or(se.map(|x| x.0)).unwrap_or(season_key);
    let n = num(e.get("episode_num")).or(se.map(|x| x.1)).unwrap_or(0);
    Some(Episode {
        id,
        season,
        num: n,
        title: if title.is_empty() { format!("Episode {n}") } else { title },
        plot: text(info.get("plot")),
        duration: num(info.get("duration_secs")).filter(|d| *d > 0),
        still: image(info.get("movie_image")),
        aired: text(info.get("releasedate")).or_else(|| text(info.get("air_date"))),
        ext: text(e.get("container_extension")).unwrap_or_else(|| "mp4".into()),
        tech: tech(&info),
        resume: None,
    })
}

pub fn series_detail(source_id: i64, id: i64, v: &Value) -> SeriesDetail {
    let info = object(v.get("info"));
    let n = clean_vod(&text(info.get("name")).unwrap_or_default());
    let mut meta: Vec<(i64, String, Option<String>)> = v
        .get("seasons")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let num = num(s.get("season_number"))?;
                    Some((num, text(s.get("name")).unwrap_or_else(|| format!("Season {num}")), image(s.get("cover")).or_else(|| image(s.get("cover_big")))))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut eps: Vec<Episode> = match v.get("episodes") {
        Some(Value::Object(m)) => m
            .iter()
            .flat_map(|(k, list)| {
                let sk = k.parse().unwrap_or(0);
                list.as_array().into_iter().flatten().filter_map(move |e| episode(e, sk))
            })
            .collect(),
        Some(Value::Array(a)) => a
            .iter()
            .flat_map(|x| match x {
                Value::Array(inner) => inner.iter().filter_map(|e| episode(e, 0)).collect::<Vec<_>>(),
                e => episode(e, 0).into_iter().collect(),
            })
            .collect(),
        _ => vec![],
    };
    eps.sort_by_key(|e| (e.season, e.num, e.id));
    let mut seasons: Vec<Season> = vec![];
    for e in eps {
        match seasons.last_mut() {
            Some(s) if s.num == e.season => s.episodes.push(e),
            _ => {
                let m = meta.iter().position(|x| x.0 == e.season).map(|i| meta.remove(i));
                seasons.push(Season {
                    num: e.season,
                    name: m.as_ref().map(|x| x.1.clone()).unwrap_or_else(|| format!("Season {}", e.season)),
                    cover: m.and_then(|x| x.2),
                    episodes: vec![e],
                });
            }
        }
    }
    SeriesDetail {
        source_id,
        id,
        title: n.title,
        year: n.year.or_else(|| text(info.get("releaseDate")).and_then(|d| d.get(..4)?.parse().ok())),
        quality: n.quality,
        cc: n.cc,
        poster: image(info.get("cover")),
        backdrop: image(info.get("backdrop_path")),
        plot: text(info.get("plot")),
        genre: text(info.get("genre")),
        cast: text(info.get("cast")),
        director: text(info.get("director")),
        rating: float(info.get("rating")).filter(|r| *r > 0.0),
        trailer: text(info.get("youtube_trailer")),
        seasons,
    }
}

pub fn attach_movie_resume(c: &Connection, d: &mut MovieDetail) -> rusqlite::Result<()> {
    d.resume = resume(c, d.source_id, "movie", d.id)?;
    Ok(())
}

pub fn attach_episode_resume(c: &Connection, d: &mut SeriesDetail) -> rusqlite::Result<()> {
    for s in &mut d.seasons {
        for e in &mut s.episodes {
            e.resume = resume(c, d.source_id, "episode", e.id)?;
        }
    }
    Ok(())
}

#[derive(serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProgressIn {
    pub source_id: i64,
    pub kind: String,
    pub id: i64,
    pub pos: f64,
    pub dur: f64,
    pub title: String,
    pub poster: Option<String>,
    pub parent: Option<i64>,
    pub ext: Option<String>,
}

pub fn save_progress(c: &Connection, p: &ProgressIn) -> rusqlite::Result<()> {
    if p.kind != "movie" && p.kind != "episode" {
        return Ok(());
    }
    let watched = p.dur > 0.0 && p.pos / p.dur >= WATCHED_AT;
    c.execute(
        "INSERT INTO progress(source_id, kind, ext_id, pos, dur, updated, watched, title, poster, parent, ext)
         VALUES(?,?,?,?,?,unixepoch(),?,?,?,?,?)
         ON CONFLICT(source_id, kind, ext_id) DO UPDATE SET pos=excluded.pos, dur=excluded.dur, updated=excluded.updated,
           watched=CASE WHEN excluded.pos < ?11 THEN max(progress.watched, excluded.watched) ELSE excluded.watched END, title=excluded.title, poster=coalesce(excluded.poster, progress.poster),
           parent=coalesce(excluded.parent, progress.parent), ext=coalesce(excluded.ext, progress.ext)",
        params![p.source_id, p.kind, p.id, p.pos, p.dur, watched as i64, p.title, p.poster, p.parent, p.ext, KEEP_WATCHED_BELOW],
    )?;
    Ok(())
}

pub fn set_watched(c: &Connection, source_id: i64, kind: &str, id: i64, watched: bool) -> rusqlite::Result<()> {
    if watched {
        c.execute(
            "UPDATE progress SET watched=1, pos=dur, updated=unixepoch() WHERE source_id=? AND kind=? AND ext_id=?",
            params![source_id, kind, id],
        )?;
    } else {
        c.execute("DELETE FROM progress WHERE source_id=? AND kind=? AND ext_id=?", params![source_id, kind, id])?;
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Continue {
    pub source_id: i64,
    pub kind: String,
    pub id: i64,
    pub title: String,
    pub poster: Option<String>,
    pub parent: Option<i64>,
    pub ext: Option<String>,
    pub pos: f64,
    pub dur: f64,
    pub updated: i64,
}

pub fn continue_watching(c: &Connection, kinds: &[&str], limit: i64) -> rusqlite::Result<Vec<Continue>> {
    let list = kinds.iter().map(|k| format!("'{}'", k.replace('\'', ""))).collect::<Vec<_>>().join(",");
    let mut st = c.prepare(&format!(
        "SELECT source_id, kind, ext_id, title, poster, parent, ext, pos, dur, updated FROM progress
         WHERE watched=0 AND pos >= 30 AND kind IN ({list}) ORDER BY updated DESC LIMIT ?"
    ))?;
    let v = st
        .query_map([limit], |r| {
            Ok(Continue {
                source_id: r.get(0)?,
                kind: r.get(1)?,
                id: r.get(2)?,
                title: r.get(3)?,
                poster: r.get(4)?,
                parent: r.get(5)?,
                ext: r.get(6)?,
                pos: r.get(7)?,
                dur: r.get(8)?,
                updated: r.get(9)?,
            })
        })?
        .collect();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn research(f: &str) -> Option<Value> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research").join(f);
        std::fs::File::open(p).ok().and_then(|f| serde_json::from_reader(f).ok())
    }

    #[test]
    fn parses_quirky_shapes() {
        let v = json!([{ "stream_id": "7", "name": "FR ★ X - 2001 [4K]", "rating": "", "added": "100", "stream_icon": "" },
                       { "stream_id": 8, "name": "Y", "rating": 7.5 }, { "name": "no id" }]);
        let it = parse_items(Kind::Movie, &v).unwrap();
        assert_eq!(it.len(), 2);
        assert_eq!((it[0].ext_id, it[0].rating, it[0].added, it[0].poster.clone()), (7, None, Some(100), None));
        assert_eq!(it[1].rating, Some(7.5));
        let m = movie_detail(1, 7, &json!({ "info": [], "movie_data": { "name": "X (1999)", "container_extension": "mkv" } }));
        assert_eq!((m.title.as_str(), m.year, m.ext.as_str(), m.tech.is_none()), ("X", Some(1999), "mkv", true));
        let s = series_detail(1, 9, &json!({ "info": { "name": "S" }, "seasons": [], "episodes": [[
            { "id": "11", "episode_num": "2", "title": "S - S01E02 - Two", "season": 1 },
            { "id": "10", "episode_num": 1, "title": "S - S01E01 - One", "season": 1 }]] }));
        assert_eq!(s.seasons.len(), 1);
        assert_eq!(s.seasons[0].episodes.iter().map(|e| (e.id, e.title.as_str())).collect::<Vec<_>>(), vec![(10, "One"), (11, "Two")]);
    }

    #[test]
    fn parses_cached_research_files() {
        let (Some(vl), Some(sl), Some(vi), Some(si)) =
            (research("vod_streams_cat.json"), research("series_cat.json"), research("vod_info.json"), research("series_info.json"))
        else {
            return;
        };
        assert_eq!(parse_items(Kind::Movie, &vl).unwrap().len(), vl.as_array().unwrap().len());
        assert_eq!(parse_items(Kind::Series, &sl).unwrap().len(), sl.as_array().unwrap().len());
        let m = movie_detail(1, 1386014, &vi);
        assert_eq!((m.title.as_str(), m.year, m.quality.as_str(), m.duration), ("En eaux troubles", Some(2018), "4K", Some(6817)));
        let t = m.tech.unwrap();
        assert_eq!((t.stereo.as_deref(), t.acodec.as_deref(), t.channels.as_deref()), (Some("3D SBS"), Some("truehd"), Some("7.1")));
        let s = series_detail(1, 33150, &si);
        assert_eq!((s.title.as_str(), s.seasons.len()), ("Sweet Tooth", 3));
        let e = &s.seasons[0].episodes[0];
        assert_eq!((e.id, e.num, e.title.as_str()), (1099536, 1, "Out of the Deep Woods"));
        assert_eq!(e.tech.as_ref().and_then(|t| t.hdr.as_deref()), Some("HDR10"));
    }

    #[test]
    fn parses_every_cached_vod_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let mut report = vec![];
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let id = |p: &str| name.strip_prefix(p).and_then(|r| r.strip_suffix(".json")).and_then(|n| n.parse::<i64>().ok());
            let Some(v) = std::fs::File::open(e.path()).ok().and_then(|f| serde_json::from_reader::<_, Value>(f).ok()) else { continue };
            if let Some(i) = id("vod_info_") {
                let m = movie_detail(1, i, &v);
                assert!(!m.title.is_empty(), "{name}: empty title");
                report.push(format!("{name}: {} ({:?}) {:?} tech={}", m.title, m.year, m.duration, m.tech.is_some()));
            } else if let Some(i) = id("series_info_") {
                let s = series_detail(1, i, &v);
                let eps: usize = s.seasons.iter().map(|x| x.episodes.len()).sum();
                assert!(!s.title.is_empty(), "{name}: empty title");
                assert!(eps > 0, "{name}: no episodes");
                for se in &s.seasons {
                    assert!(se.episodes.windows(2).all(|w| (w[0].season, w[0].num) <= (w[1].season, w[1].num)), "{name}: unsorted");
                }
                report.push(format!("{name}: {} · {} seasons · {eps} episodes", s.title, s.seasons.len()));
            } else if id("vod_streams_").is_some() || name == "vod_streams_cat.json" {
                let n = v.as_array().map_or(0, |a| a.len());
                let it = parse_items(Kind::Movie, &v).unwrap();
                assert_eq!(it.len(), n, "{name}: dropped movies");
                let titles = it.iter().filter(|x| !clean_vod(&x.name).title.is_empty()).count();
                assert_eq!(titles, n, "{name}: empty cleaned titles");
                report.push(format!("{name}: {n} movies"));
            } else if id("series_").is_some() || name == "series_cat.json" {
                let n = v.as_array().map_or(0, |a| a.len());
                assert_eq!(parse_items(Kind::Series, &v).unwrap().len(), n, "{name}: dropped series");
                report.push(format!("{name}: {n} series"));
            }
        }
        report.sort();
        println!("{}", report.join("\n"));
    }

    #[test]
    fn progress_and_continue() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        let p = |pos: f64| ProgressIn {
            source_id: 1, kind: "movie".into(), id: 5, pos, dur: 1000.0, title: "M".into(), poster: None, parent: None, ext: Some("mkv".into()),
        };
        save_progress(&c, &p(120.0)).unwrap();
        assert_eq!(continue_watching(&c, &["movie"], 10).unwrap().len(), 1);
        save_progress(&c, &p(950.0)).unwrap();
        assert!(resume(&c, 1, "movie", 5).unwrap().unwrap().watched);
        assert!(continue_watching(&c, &["movie"], 10).unwrap().is_empty());
        save_progress(&c, &p(10.0)).unwrap();
        assert!(resume(&c, 1, "movie", 5).unwrap().unwrap().watched);
        save_progress(&c, &p(400.0)).unwrap();
        assert!(!resume(&c, 1, "movie", 5).unwrap().unwrap().watched);
        assert_eq!(continue_watching(&c, &["movie"], 10).unwrap().len(), 1);
    }
}
