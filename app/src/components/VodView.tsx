import { useEffect, useRef } from "react";
import type { ContinueItem, Episode, MovieDetail, Resume, SeriesDetail, Tech, VodItem } from "../api";
import { openMenu } from "../actions";
import { useStore } from "../store";
import { cx, hms, imgSrc } from "../util";
import {
  refreshContinue, closeDetail, epCode, openDetail, playEpisode, playMovie, resumeEpisode, selectCategory, setSeason, setSort, showMore, SORTS, toggleWatched,
} from "../vod";
import { Icon } from "./Icon";
import { codecName } from "./Player";

const resLabel = (t: Tech) => {
  const w = t.width ?? 0, h = t.height ?? 0;
  if (!w || !h) return "";
  const eyeW = t.stereo?.includes("SBS") ? w / 2 : w;
  const eyeH = t.stereo?.includes("TAB") ? h / 2 : h;
  return eyeW >= 3200 || eyeH >= 2000 ? "4K" : eyeW >= 1800 || eyeH >= 1000 ? "1080p" : eyeW >= 1200 || eyeH >= 700 ? "720p" : `${eyeH}p`;
};

function techBadges(t: Tech | null, ext: string) {
  if (!t) return [ext.toUpperCase()];
  const tenBit = /10/.test(t.profile ?? "");
  return [
    t.stereo ?? "",
    resLabel(t),
    t.hdr ?? "",
    t.vcodec ? `${codecName(t.vcodec)}${tenBit ? " 10-bit" : ""}` : "",
    t.acodec ? `${codecName(t.acodec)} ${t.channels ?? ""}`.trim() : "",
    t.kbps ? `${(t.kbps / 1000).toFixed(1)} Mb/s` : "",
    ext.toUpperCase(),
  ].filter(Boolean);
}

function Badges({ t, ext }: { t: Tech | null; ext: string }) {
  return (
    <div className="meta">
      {techBadges(t, ext).map(b => (
        <span key={b} className={cx("badge q", /HDR|HLG/.test(b) && "hdr")}>
          {b}
        </span>
      ))}
      <span className={cx("conf", t ? "provider" : "estimated")} title={t ? "From the provider's file probe; the player measures the real stream once it opens" : "The provider gave no technical details for this title"}>
        {t ? "Provider info" : "No tech info"}
      </span>
    </div>
  );
}

const dur = (s: number | null) => (s ? (s >= 3600 ? `${Math.floor(s / 3600)} h ${String(Math.round((s % 3600) / 60)).padStart(2, "0")}` : `${Math.round(s / 60)} min`) : "");
const leftText = (r: { pos: number; dur: number }) => `${dur(Math.max(60, r.dur - r.pos))} left`;
const canResume = (r: Resume | null) => !!r && !r.watched && r.pos >= 30;

function Poster({ it }: { it: VodItem }) {
  return (
    <button className={cx("poster", it.watched && "watched")} data-vod onClick={() => openDetail(it)}>
      <div className="img">
        {it.rating ? (
          <span className="rt">
            <Icon id="star" sm fill />
            {it.rating.toFixed(1)}
          </span>
        ) : null}
        {it.quality && <span className="ql">{it.quality}</span>}
        {it.poster && <img loading="lazy" src={imgSrc(it.poster)} alt="" onError={e => e.currentTarget.remove()} />}
        {!it.poster && <span className="ph">{it.title}</span>}
        {it.progress != null && !it.watched && it.progress > 0.01 && (
          <div className="pbar">
            <i style={{ width: `${Math.min(100, it.progress * 100).toFixed(0)}%` }} />
          </div>
        )}
        {it.watched && <span className="wd"><Icon id="check" sm /></span>}
      </div>
      <div className="nm">{it.title}</div>
      <div className="sub">{[it.year, it.genre?.split(",")[0]].filter(Boolean).join(" · ") || (it.kind === "movie" ? "Movie" : "Series")}</div>
    </button>
  );
}

function ContinueCard({ c }: { c: ContinueItem }) {
  const open = () =>
    openDetail({ sourceId: c.sourceId, kind: c.kind === "movie" ? "movie" : "series", id: c.kind === "movie" ? c.id : c.parent ?? c.id, title: c.title });
  const [main, ...rest] = c.title.split(" · ");
  return (
    <button className="cwc" data-vod onClick={open}>
      {c.poster ? <img src={imgSrc(c.poster)} alt="" onError={e => e.currentTarget.remove()} /> : null}
      <div className="o">
        <b>{c.kind === "movie" ? c.title : main}</b>
        <small>{[...rest, leftText(c)].join(" · ")}</small>
        <div className="bar">
          <i style={{ width: `${Math.min(100, (c.pos / Math.max(1, c.dur)) * 100).toFixed(0)}%` }} />
        </div>
      </div>
    </button>
  );
}

function Categories() {
  const v = useStore(s => s.vod);
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    ref.current?.querySelector(".grp.on")?.scrollIntoView({ block: "nearest" });
  }, [v.cat?.id, v.cats.length]);
  return (
    <aside className="groups vod-cats" aria-label="Categories" ref={ref}>
      <h3>Categories</h3>
      {v.cats.length === 0 && !v.loading && <div className="empty-note">No categories. Movies and series need an Xtream Codes playlist.</div>}
      {v.cats.map(c => (
        <button
          key={`${c.sourceId}:${c.id}`}
          data-cat
          className={cx("grp", v.cat?.id === c.id && v.cat.sourceId === c.sourceId && "on")}
          onClick={() => selectCategory(c.sourceId, c.id)}
          title={c.fetched ? undefined : "Opens the list from the provider (one request)"}
        >
          <span className="flag">{c.cc || "··"}</span>
          <span className="nm">{c.dn}</span>
          <span className="n">{c.items ?? ""}</span>
        </button>
      ))}
    </aside>
  );
}

export function VodView() {
  const v = useStore(s => s.vod);
  useEffect(() => {
    const t = window.setInterval(() => refreshContinue(), 5000);
    return () => clearInterval(t);
  }, []);
  const gridRef = useRef<HTMLDivElement>(null);
  const isM = v.kind === "movie";
  const cat = v.cats.find(c => c.id === v.cat?.id && c.sourceId === v.cat?.sourceId);
  useEffect(() => {
    gridRef.current?.scrollTo({ top: 0 });
  }, [v.cat?.id, v.sort]);
  const onScroll = (e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    if (el.scrollTop + el.clientHeight > el.scrollHeight - 900) showMore();
  };
  return (
    <section className="view on vod-view">
      <div className="vod-head">
        <h2>{isM ? "Movies" : "Series"}</h2>
        {SORTS.map(([k, label]) => (
          <button key={k} className={cx("chip", v.sort === k && "on")} onClick={() => setSort(k)}>
            {label}
          </button>
        ))}
        <span className="vod-count">
          {cat ? `${v.items.length} ${isM ? "movies" : "series"}${cat.fetched ? ` · list from ${new Date(cat.fetched * 1000).toLocaleString([], { dateStyle: "short", timeStyle: "short" })}` : ""}${v.updating ? " · updating…" : ""}` : ""}
        </span>
        {cat && (
          <button className="btn sm" onClick={() => selectCategory(cat.sourceId, cat.id, true)} disabled={v.loading} title="Download this category again (one request)">
            <Icon id="refresh" sm /> Refresh
          </button>
        )}
      </div>
      <div className="vod-body">
        <Categories />
        <div className="vod-grid" ref={gridRef} onScroll={onScroll}>
          {v.cont.length > 0 && (
            <>
              <h3>Continue watching</h3>
              <div className="cw">
                {v.cont.map(c => (
                  <ContinueCard key={`${c.kind}:${c.id}`} c={c} />
                ))}
              </div>
            </>
          )}
          <h3>{cat?.dn ?? (isM ? "Movies" : "Series")}</h3>
          {!v.loading && v.error && <div className="empty-note">{v.error}</div>}
          {!v.loading && !v.error && cat && v.items.length === 0 && <div className="empty-note">This category is empty.</div>}
          <div className="posters" aria-busy={v.loading}>
            {v.loading
              ? Array.from({ length: 18 }, (_, i) => (
                  <div key={i} className="poster sk" aria-hidden="true">
                    <div className="img" />
                    <div className="nm" />
                    <div className="sub" />
                  </div>
                ))
              : v.items.slice(0, v.shown).map(it => <Poster key={`${it.sourceId}:${it.id}`} it={it} />)}
          </div>
          {v.shown < v.items.length && (
            <div className="more">
              <button className="btn sm" onClick={showMore}>
                Show more ({v.items.length - v.shown})
              </button>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}

function Header({ kind, d, extra }: { kind: string; d: MovieDetail | SeriesDetail; extra?: React.ReactNode }) {
  return (
    <>
      <div className="meta">
        <span className="badge q">{kind}</span>
        {d.rating ? (
          <span className="rating">
            <Icon id="star" sm fill /> {d.rating.toFixed(1)}
          </span>
        ) : null}
        {[d.year, extra, d.genre].filter(Boolean).map((x, i) => (
          <span key={i}>{i ? "· " : ""}{x}</span>
        ))}
      </div>
      <h1>{d.title}</h1>
    </>
  );
}

function Credits({ d }: { d: MovieDetail | SeriesDetail }) {
  const rows: [string, string | null | undefined][] = [
    ["Director", d.director],
    ["Cast", d.cast],
    ["Country", "country" in d ? d.country : null],
  ];
  const shown = rows.filter(r => r[1]);
  if (!shown.length) return null;
  return (
    <div className="kv">
      {shown.map(([k, val]) => (
        <span key={k} style={{ display: "contents" }}>
          <b>{k}</b>
          <span>{val}</span>
        </span>
      ))}
    </div>
  );
}

function MoviePage({ d }: { d: MovieDetail }) {
  const r = d.resume;
  const meta = { title: d.title, dur: d.duration ?? r?.dur ?? 0, poster: d.backdrop ?? d.poster, parent: null, ext: d.ext };
  return (
    <>
      <Header kind="Movie" d={d} extra={dur(d.duration)} />
      <Badges t={d.tech} ext={d.ext} />
      <div className="btns">
        <button className="btn pri" autoFocus onClick={() => playMovie(d)}>
          <Icon id="play" sm fill /> {canResume(r) ? `Resume ${hms(r!.pos)}` : "Play"}
        </button>
        {canResume(r) && (
          <button className="btn" onClick={() => playMovie(d, true)}>
            <Icon id="catchup" sm /> From start
          </button>
        )}
        <button className="btn" onClick={() => toggleWatched(d.sourceId, "movie", d.id, !r?.watched, meta)}>
          <Icon id={r?.watched ? "x" : "check"} sm /> {r?.watched ? "Mark unwatched" : "Mark watched"}
        </button>
      </div>
      {canResume(r) && (
        <div className="resume-bar">
          <i style={{ width: `${((r!.pos / Math.max(1, r!.dur)) * 100).toFixed(0)}%` }} />
          <span>{leftText(r!)}</span>
        </div>
      )}
      {d.note && <p className="empty-note">{d.note}</p>}
      <p>{d.plot ?? "No description from the provider."}</p>
      <Credits d={d} />
    </>
  );
}

function EpisodeRow({ d, e }: { d: SeriesDetail; e: Episode }) {
  const r = e.resume;
  const meta = { title: `${d.title} · ${epCode(e)} · ${e.title}`, dur: e.duration ?? r?.dur ?? 0, poster: e.still ?? d.backdrop, parent: d.id, ext: e.ext };
  const tech = e.tech ? [e.tech.stereo, resLabel(e.tech), e.tech.hdr, e.tech.kbps ? `${(e.tech.kbps / 1000).toFixed(1)} Mb/s` : ""].filter(Boolean).join(" ") : "";
  return (
    <button
      className={cx("ep", r?.watched && "watched")}
      data-ep
      onClick={() => playEpisode(d, e)}
      onContextMenu={ev =>
        openMenu(ev, [
          { label: canResume(r) ? `Resume ${hms(r!.pos)}` : "Play", run: () => playEpisode(d, e) },
          { label: "Play from start", run: () => playEpisode(d, e, true), disabled: !canResume(r) },
          { label: r?.watched ? "Mark unwatched" : "Mark watched", run: () => toggleWatched(d.sourceId, "episode", e.id, !r?.watched, meta) },
        ])
      }
    >
      <span className="no">{e.num}</span>
      {e.still ? <img loading="lazy" src={imgSrc(e.still)} alt="" onError={ev => ev.currentTarget.replaceWith(Object.assign(document.createElement("span"), { className: "noimg" }))} /> : <span className="noimg" />}
      <span>
        <span className="d">{[dur(e.duration), tech, e.aired].filter(Boolean).join(" · ")}</span>
        <b>{e.title}</b>
        <small>{e.plot ?? ""}</small>
        {canResume(r) && (
          <span className="ep-prog">
            <i style={{ width: `${((r!.pos / Math.max(1, r!.dur)) * 100).toFixed(0)}%` }} />
          </span>
        )}
      </span>
    </button>
  );
}

function SeriesPage({ d, season }: { d: SeriesDetail; season: number }) {
  const s = d.seasons.find(x => x.num === season) ?? d.seasons[0];
  const next = resumeEpisode(d);
  const all = d.seasons.flatMap(x => x.episodes);
  const first = all[0];
  return (
    <>
      <Header kind="Series" d={d} extra={`${d.seasons.length} season${d.seasons.length === 1 ? "" : "s"}`} />
      {first && <Badges t={first.tech} ext={first.ext} />}
      <div className="btns">
        {next && (
          <button className="btn pri" autoFocus onClick={() => playEpisode(d, next)}>
            <Icon id="play" sm fill /> {canResume(next.resume) ? `Resume ${epCode(next)}` : `Play ${epCode(next)}`}
          </button>
        )}
      </div>
      <p>{d.plot ?? "No description from the provider."}</p>
      <Credits d={d} />
      {d.seasons.length === 0 && <p className="empty-note">The provider lists no episodes for this series.</p>}
      {d.seasons.length > 0 && (
        <>
          <div className="seasons">
            {d.seasons.map(x => (
              <button key={x.num} className={cx("chip", x.num === s?.num && "on")} onClick={() => setSeason(x.num)}>
                {x.name}
                <small>{x.episodes.filter(e => e.resume?.watched).length}/{x.episodes.length}</small>
              </button>
            ))}
          </div>
          <div className="eps">
            {s?.episodes.map(e => (
              <EpisodeRow key={e.id} d={d} e={e} />
            ))}
          </div>
        </>
      )}
    </>
  );
}

export function Detail() {
  const det = useStore(s => s.detail);
  const player = useStore(s => s.player);
  if (!det || player) return null;
  const d = det.kind === "loading" ? null : det.data;
  const bd = imgSrc(d?.backdrop ?? d?.poster);
  return (
    <div className="detail" role="dialog" aria-label={d?.title ?? "Loading"}>
      <button className="close" onClick={closeDetail} aria-label="Close (Esc)">
        <Icon id="x" />
      </button>
      {bd && <div className={cx("bd", !d?.backdrop && "blur")} style={{ backgroundImage: `url("${bd}")` }} />}
      <div className="wrap">
        {d?.poster ? <img src={imgSrc(d.poster)} alt="" onError={e => (e.currentTarget.style.visibility = "hidden")} /> : <span className="poster-ph" />}
        <div>
          {det.kind === "loading" && (
            <>
              <h1>{det.title}</h1>
              <p className="empty-note">Loading details…</p>
            </>
          )}
          {det.kind === "movie" && <MoviePage d={det.data} />}
          {det.kind === "series" && <SeriesPage d={det.data} season={det.season} />}
        </div>
      </div>
    </div>
  );
}

