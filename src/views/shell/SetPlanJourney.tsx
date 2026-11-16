import { useMemo, useState } from "react";
import { journey, time, type PlanTrack, type Recipe } from "@/lib/setPlan";
import { meanScale, recipeTarget, smoothIntensity } from "@/lib/setPlanJourney";
import { JOURNEY_HEIGHT } from "@/lib/shellDimensions";
import { usePreferencesContext } from "@/store/usePreferences";
import { ResizeHandle } from "@/views/shared/ResizeHandle";
import styles from "./SetPlanJourney.module.css";

export function SetPlanJourney({ tracks, recipe, selected, broken, onChoose }: {
  tracks: PlanTrack[]; recipe: Recipe; selected: string | null; broken: string[][]; onChoose: (track: PlanTrack) => void;
}) {
  const { preferences, update } = usePreferencesContext();
  const height = preferences.view.setPlanJourneyHeight;
  const [zoom, setZoom] = useState(1);
  const route = useMemo(() => journey(tracks), [tracks]);
  const curves = useMemo(() => tracks.map(t => smoothIntensity(t.curve ?? [], t.curveStep)), [tracks]);
  const peak = useMemo(() => {
    let top: { value: number; index: number } | null = null;
    for (const [index, curve] of curves.entries()) {
      const track = tracks[index]!;
      for (const [sample, value] of curve.entries()) {
        const second = (track.curveOffset ?? 0) + sample * (track.curveStep ?? 1);
        if (second <= route.blocks[index]!.duration && (!top || value > top.value)) top = { value, index };
      }
    }
    return top;
  }, [curves, tracks, route]);
  const targets = tracks.map((_, i) => recipeTarget(recipe.intensity?.shape, i / Math.max(1, tracks.length - 1)));
  const scale = meanScale([...tracks.map(t => t.measuredMean), ...targets]);
  const meanY = (v: number) => 74 - (v - scale.low) / (scale.high - scale.low) * 68;
  const targetPoints = [
    ...(targets[0] == null ? [] : [`0,${meanY(targets[0])}`]),
    ...route.blocks.flatMap((b, i) => targets[i] == null ? [] : [`${(b.start + b.duration / 2) / route.total * 1000},${meanY(targets[i])}`]),
    ...(targets.at(-1) == null ? [] : [`1000,${meanY(targets.at(-1)!)}`]),
  ].join(" ");
  const selectedAt = tracks.findIndex(t => t.id === selected);
  const missing = tracks.reduce((count, t) => count + Number(!t.curve?.length), 0);
  return <div className={styles.root} data-testid="set-plan-journey">
    <div className={styles.heading}>
      <strong>JOURNEY</strong><span>Intensity · 20 s average · full track lengths</span>
      {peak ? <button className={styles.peak} title="Highest 20-second average" onClick={() => onChoose(tracks[peak.index]!)}>Peak · {String(peak.index + 1).padStart(2, "0")} · {peak.value.toFixed(2)}</button> : null}
      <div className={styles.zoom} role="group" aria-label="Journey zoom">
        {[1, 2, 4].map(value => <button key={value} aria-pressed={zoom === value} onClick={() => setZoom(value)}>{value === 1 ? "Fit" : `${value}x`}</button>)}
      </div>
    </div>
    <div className={styles.selection} data-testid="journey-selection">{selectedAt >= 0 ? <><b>{String(selectedAt + 1).padStart(2, "0")} · {tracks[selectedAt]!.title}</b><span>{tracks[selectedAt]!.row?.artist}</span></> : "Select a track in the journey"}</div>
    <div className={styles.chart}>
      <div className={styles.axis} aria-hidden="true">
        <div style={{ height, marginTop: 48 }}>{[1, 0.5, 0].map(v => <span key={v} style={{ top: `${(1 - v) * 100}%` }}>{v.toFixed(1)}</span>)}</div>
        <div className={styles.meanAxis}><span style={{ top: 6 }}>{scale.high.toFixed(2)}</span><span style={{ top: 74 }}>{scale.low.toFixed(2)}</span></div>
      </div>
      <div className={styles.scroll} data-testid="journey-scroll" tabIndex={0} role="region" aria-label="Scrollable Set plan journey">
        <div className={styles.timeline} style={{ width: `${zoom * 100}%` }}>
          <div className={styles.landscape} style={{ height: height + 72 }}>
            <svg style={{ top: 48, height }} viewBox="0 0 1000 100" preserveAspectRatio="none" aria-hidden="true">
              {[0, 0.5, 1].map(v => <line key={v} x1="0" x2="1000" y1={100 - v * 100} y2={100 - v * 100} className={styles.grid} />)}
              {route.blocks.map((b, index) => {
                const x = b.start / route.total * 1000, w = b.duration / route.total * 1000;
                const values = curves[index]!;
                const points = values.flatMap((v, i) => {
                  const second = (b.track.curveOffset ?? 0) + i * (b.track.curveStep ?? 1);
                  return second <= b.duration ? [`${x + second / route.total * 1000},${100 - v * 100}`] : [];
                });
                const firstX = points[0]?.split(",")[0], lastX = points.at(-1)?.split(",")[0];
                return <g key={b.track.id} data-journey-track={b.track.id}>
                  <rect x={x} width={w} height="100" className={b.track.id === selected ? styles.selected : styles.block} />
                  {points.length ? <><polygon points={`${firstX},100 ${points.join(" ")} ${lastX},100`} className={styles.area} /><polyline points={points.join(" ")} className={styles.curve} /></> : <line x1={x + 2} x2={x + w - 2} y1="96" y2="96" className={styles.missing} />}
                </g>;
              })}
            </svg>
            <div className={styles.blocks}>{route.blocks.map((b, i) => <button key={b.track.id} style={{ width: `${b.duration / route.total * 100}%` }}
              aria-label={`Journey ${i + 1}: ${b.track.title}`} aria-pressed={selected === b.track.id} aria-description={broken[i - 1]?.length ? `Incoming transition: ${broken[i - 1]!.join("; ")}` : undefined}
              title={`${i + 1}. ${b.track.title} · ${b.track.row?.artist ?? ""} · ${time(b.start)}${b.track.curve ? "" : " · No measured Intensity"}`}
              onClick={() => onChoose(b.track)}>
              <b>{String(i + 1).padStart(2, "0")}{broken[i - 1]?.length ? " ⚠" : ""}</b><span>{b.track.title}</span><small>{time(b.start)}</small>
            </button>)}</div>
          </div>
          <div className={styles.meanHeading}>MEAN INTENSITY <span>━ Measured · ┄ Recipe target · scale {scale.low.toFixed(2)}–{scale.high.toFixed(2)}</span></div>
          <svg className={styles.means} viewBox="0 0 1000 80" preserveAspectRatio="none" role="img" aria-label={`Track mean Intensity against Recipe target, scale ${scale.low.toFixed(2)} to ${scale.high.toFixed(2)}`}>
            {[6, 40, 74].map(y => <line key={y} x1="0" x2="1000" y1={y} y2={y} className={styles.grid} />)}
            {route.blocks.map((b, i) => {
              const v = b.track.measuredMean;
              if (v == null) return null;
              const x = b.start / route.total * 1000, end = (b.start + b.duration) / route.total * 1000;
              const previous = tracks[i - 1]?.measuredMean;
              return <path key={b.track.id} d={`M${x},${meanY(previous ?? v)} V${meanY(v)} H${end}`} className={styles.mean}><title>{`${i + 1}. ${b.track.title}: ${v.toFixed(2)}`}</title></path>;
            })}
            {targetPoints ? <polyline points={targetPoints} className={styles.target} /> : null}
          </svg>
        </div>
      </div>
    </div>
    <div className={styles.foot}><span>{missing ? `${missing} ${missing === 1 ? "track has" : "tracks have"} no measured Intensity · dashed placeholder · run wreckordbox intensity measure` : "All tracks have measured Intensity"}</span><span>{time(route.total)}</span></div>
    <ResizeHandle className={styles.resize} label="Journey height" axis="y" value={height} bounds={JOURNEY_HEIGHT} onChange={setPlanJourneyHeight => update("view", { setPlanJourneyHeight })} />
  </div>;
}
