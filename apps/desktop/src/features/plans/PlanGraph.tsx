import {
  Handle,
  MarkerType,
  MiniMap,
  Position,
  ReactFlow,
  type Edge,
  type Node,
  type NodeProps,
  type ReactFlowInstance,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useEffect, useMemo, useRef, useState } from "react";
import { ResizablePane } from "../../components/aaop/ResizablePane";
import { StatusIcon } from "../../components/aaop/Status";
import type { PlanDetail, PlanStep } from "../../lib/api";
import { statusInfo } from "../../lib/status";
import {
  blockers,
  criticalPath,
  layoutPlan,
  readySteps,
  STEP_H,
  STEP_W,
  type PlanGraphLayout,
} from "./graphLayout";
import { StepDetailPanel } from "./StepDetailPanel";

type StepData = {
  step: PlanStep;
  dim: boolean;
  hot: boolean;
  selected: boolean;
  ready: boolean;
  critical: boolean;
};
type ColumnData = {
  name: string;
  index: number;
  faded: boolean;
  merged: number;
  total: number;
  round: number;
};

function StepCard({ data }: NodeProps<Node<StepData, "step">>) {
  const s = data.step;
  const tone = statusInfo(s.status).tone;
  return (
    <div
      className="ao-graph-step"
      data-tone={tone}
      data-status={s.status}
      data-dim={data.dim || undefined}
      data-hot={data.hot || undefined}
      data-selected={data.selected || undefined}
      data-critical={data.critical || undefined}
      style={{ width: STEP_W, height: STEP_H }}
      title={`${s.key} · ${statusInfo(s.status).label}\n${s.title}${s.statusReason ? `\n${s.statusReason}` : ""}`}
    >
      <Handle id="l" type="target" position={Position.Left} isConnectable={false} />
      <Handle id="t" type="target" position={Position.Top} isConnectable={false} />
      <Handle id="rt" type="target" position={Position.Right} isConnectable={false} />
      <div className="ao-graph-step-title">{s.title}</div>
      <div className="ao-graph-step-meta">
        <span className="ao-graph-status" aria-label={statusInfo(s.status).label}>
          <StatusIcon status={s.status} size={12} />
        </span>
        <span className="mono ao-graph-key">{s.key}</span>
        <span className="ao-graph-chips">
          {data.ready ? <span className="ao-chip ao-chip-ready">Ready</span> : null}
          {s.autoRetriesUsed > 0 ? (
            <span className="ao-chip" title={`Retried ${s.autoRetriesUsed} times`}>
              ↻ {s.autoRetriesUsed}
            </span>
          ) : null}
          {s.review?.verdict === "approve" ? (
            <span className="ao-chip" title="The reviewer approved this step">
              ✓ Reviewed
            </span>
          ) : null}
        </span>
      </div>
      <Handle id="r" type="source" position={Position.Right} isConnectable={false} />
      <Handle id="b" type="source" position={Position.Bottom} isConnectable={false} />
    </div>
  );
}

function Column({ data }: NodeProps<Node<ColumnData, "column">>) {
  const share = data.total ? data.merged / data.total : 0;
  return (
    <div className="ao-graph-column" data-faded={data.faded || undefined}>
      <div className="ao-graph-column-head" title={data.name}>
        <span className="ao-graph-column-name">
          {data.index + 1}. {data.name}
        </span>
        <span className="ao-graph-column-meta">
          {data.faded ? `Done in an earlier round` : `${data.merged}/${data.total} merged`}
        </span>
        <span className="ao-graph-progress" aria-hidden>
          <span style={{ width: `${Math.round(share * 100)}%` }} />
        </span>
      </div>
    </div>
  );
}

const nodeTypes = { step: StepCard, column: Column };

/** The layout depends on the plan's shape, not on statuses: recompute only when it changes. */
function shapeOf(plan: PlanDetail): string {
  return JSON.stringify([
    plan.milestones.map((m) => [m.id, m.name, Boolean(m.approvedAt)]),
    plan.steps.map((s) => [s.id, s.milestoneId, s.position, s.dependsOn]),
    plan.round,
  ]);
}

const LEGEND: [string, string][] = [
  ["success", "Merged"],
  ["running", "Running"],
  ["approval", "Waiting for you"],
  ["attention", "Needs you"],
  ["failed", "Conflict"],
  ["neutral", "Not started"],
];

/**
 * The plan as a graph: milestones are columns, steps are placed by their dependencies. Pointing
 * at a step lights what it waits for; clicking opens its details beside the graph.
 */
export function PlanGraph({
  plan,
  onOpen,
  onEditInList,
}: {
  plan: PlanDetail;
  onOpen: (step: PlanStep) => void;
  onEditInList?: ((step: PlanStep) => void) | undefined;
}) {
  const shape = shapeOf(plan);
  // The layout follows the plan's shape, not its statuses.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const layout = useMemo<PlanGraphLayout>(() => layoutPlan(plan), [shape]);

  const [hover, setHover] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [showCritical, setShowCritical] = useState(false);
  const [showMap, setShowMap] = useState(false);
  const focus = hover ?? selected;
  const path = useMemo(() => (focus ? blockers(plan, focus) : null), [plan, focus]);
  const ready = useMemo(() => readySteps(plan), [plan]);
  const critical = useMemo(() => criticalPath(plan), [plan]);
  const criticalIds = useMemo(() => new Set(critical.ids), [critical]);
  const stepOf = (id: string | null) => plan.steps.find((s) => s.id === id) ?? null;
  const selectedStep = stepOf(selected);

  const nodes = useMemo<Node[]>(() => {
    const lit = (id: string) => {
      if (path) return id === focus || path.ids.has(id);
      if (showCritical) return criticalIds.has(id);
      return true;
    };
    return [
      ...layout.columns.map<Node<ColumnData, "column">>((c) => ({
        id: `col:${c.id}`,
        type: "column",
        position: { x: c.x, y: c.y },
        data: {
          name: c.name,
          index: c.index,
          faded: c.faded,
          merged: plan.steps.filter((s) => s.milestoneId === c.id && s.status === "merged").length,
          total: c.total,
          round: plan.round,
        },
        style: { width: c.width, height: c.height },
        draggable: false,
        selectable: false,
        focusable: false,
        zIndex: 0,
      })),
      ...layout.steps.map<Node<StepData, "step">>((g) => {
        const s = stepOf(g.id) ?? g.step;
        return {
          id: g.id,
          type: "step",
          position: { x: g.x, y: g.y },
          data: {
            step: s,
            dim: !lit(g.id),
            hot: Boolean(path?.ids.has(g.id)),
            selected: g.id === selected,
            ready: ready.has(g.id),
            critical: showCritical && criticalIds.has(g.id),
          },
          draggable: false,
          zIndex: 2,
        };
      }),
    ];
    // stepOf reads plan, which is a dependency.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [layout, plan, path, focus, selected, ready, showCritical, criticalIds]);

  const edges = useMemo<Edge[]>(() => {
    return layout.edges
      .filter((e) => !e.redundant || (focus && (e.source === focus || e.target === focus)))
      .map((e) => {
        const hot =
          (path?.edges.has(e.id) ?? false) ||
          (focus !== null && (e.source === focus || e.target === focus));
        const crit = showCritical && !path && critical.edges.has(e.id);
        const dim = (path || showCritical) && !hot && !crit;
        const cls = hot ? "ao-edge-hot" : crit ? "ao-edge-critical" : dim ? "ao-edge-dim" : "";
        const handles =
          e.route === "down"
            ? { sourceHandle: "b", targetHandle: "t", type: "straight" }
            : e.route === "side"
              ? { sourceHandle: "r", targetHandle: "rt", type: "smoothstep" }
              : { sourceHandle: "r", targetHandle: "l", type: "default" };
        return {
          id: e.id,
          source: e.source,
          target: e.target,
          ...handles,
          className: cls,
          markerEnd: { type: MarkerType.ArrowClosed, width: 14, height: 14 },
          // Plain lines pass behind the cards; lit ones are drawn on top.
          zIndex: hot || crit ? 3 : 1,
        };
      });
  }, [layout, path, focus, showCritical, critical]);

  // Start readable at the top left; never smaller than 60 % so text stays legible.
  const box = useRef<HTMLDivElement>(null);
  const flow = useRef<ReactFlowInstance | null>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const [wide, setWide] = useState(true);
  const [boxWidth, setBoxWidth] = useState(0);
  const content = Math.max(1, ...layout.columns.map((c) => c.x + c.width));
  const zoom = boxWidth ? Math.min(1, Math.max(0.6, (boxWidth - 32) / content)) : 1;
  const place = () => {
    if (!flow.current || boxWidth === 0) return;
    void flow.current.setViewport({ x: 16, y: 12, zoom });
  };
  const placeRef = useRef(place);
  useEffect(() => {
    placeRef.current = place;
  });
  useEffect(() => placeRef.current(), [layout, zoom]);
  useEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => setBoxWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => {
    const el = wrap.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => setWide(el.clientWidth >= 1100));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => {
    if (!selected) return;
    const onKey = (e: KeyboardEvent) => (e.key === "Escape" ? setSelected(null) : undefined);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected]);

  if (plan.steps.length === 0) return <p className="small m-0 text-ink-muted">No steps yet.</p>;
  const running = plan.steps.filter((s) => ["running", "reviewing"].includes(s.status)).length;
  const needYou = plan.steps.filter((s) =>
    ["with_you", "awaiting_merge", "conflict", "needs_you"].includes(s.status),
  ).length;
  const keyOf = (id: string) => stepOf(id)?.key ?? "?";
  const criticalLine =
    critical.ids.length > 0
      ? `Critical path: ${critical.ids.length} step(s) left (${
          critical.ids.length > 4
            ? `${keyOf(critical.ids[0] ?? "")} → … → ${keyOf(critical.ids.at(-1) ?? "")}`
            : critical.ids.map(keyOf).join(" → ")
        }).`
      : "Nothing is left to do.";

  const panel = selectedStep ? (
    <StepDetailPanel
      plan={plan}
      step={selectedStep}
      onClose={() => setSelected(null)}
      onSelect={setSelected}
      onEditInList={onEditInList}
    />
  ) : null;

  return (
    <div ref={wrap} className="flex flex-none flex-col gap-2">
      <div className="ao-graph-toolbar">
        <span className="small text-ink-muted">
          {ready.size} ready to start · {running} running · {needYou} need you
        </span>
        <span className="flex-1" />
        <button
          type="button"
          className="ao-graph-tool"
          aria-pressed={showCritical}
          onClick={() => setShowCritical(!showCritical)}
        >
          Critical path
        </button>
        <button
          type="button"
          className="ao-graph-tool"
          onClick={() => void flow.current?.fitView({ padding: 0.06, duration: 250 })}
        >
          Fit
        </button>
        <button
          type="button"
          className="ao-graph-tool"
          aria-pressed={showMap}
          onClick={() => setShowMap(!showMap)}
        >
          Minimap
        </button>
      </div>
      <div
        className="ao-graph-frame"
        // As tall as the graph at its starting zoom, so no empty band is left below it.
        style={{
          height: `min(72vh, ${Math.max(320, Math.round((layout.columns[0]?.height ?? 0) * zoom) + 56)}px)`,
        }}
      >
        <div ref={box} className="ao-graph" aria-label="Plan graph" role="figure">
          <ReactFlow
            nodes={nodes}
            edges={edges}
            nodeTypes={nodeTypes}
            nodesDraggable={false}
            nodesConnectable={false}
            elementsSelectable={false}
            minZoom={0.2}
            maxZoom={1.6}
            proOptions={{ hideAttribution: true }}
            onInit={(instance) => {
              flow.current = instance;
              placeRef.current();
            }}
            onNodeMouseEnter={(_, n) => (n.type === "step" ? setHover(n.id) : undefined)}
            onNodeMouseLeave={() => setHover(null)}
            onNodeClick={(_, n) => (n.type === "step" ? setSelected(n.id) : undefined)}
            onPaneClick={() => setSelected(null)}
            onNodeDoubleClick={(_, n) => {
              const s = n.type === "step" ? stepOf(n.id) : null;
              if (s) onOpen(s);
            }}
          >
            {showMap ? (
              <MiniMap
                pannable
                zoomable
                ariaLabel="Overview of the plan graph"
                bgColor="var(--bg-200)"
                maskColor="color-mix(in srgb, var(--bg-300) 55%, transparent)"
                nodeColor={(n) => (n.type === "column" ? "transparent" : "var(--line-strong)")}
                style={{ width: 180, height: 120 }}
              />
            ) : null}
          </ReactFlow>
          {boxWidth >= 760 ? (
            <span className="ao-graph-legend ao-graph-legend-float" aria-label="Colours">
              {LEGEND.map(([tone, label]) => (
                <span key={tone} className="small text-ink-faint">
                  <i data-tone={tone} />
                  {label}
                </span>
              ))}
            </span>
          ) : null}
          {panel && !wide ? <div className="ao-step-panel-overlay">{panel}</div> : null}
        </div>
        {panel && wide ? (
          <ResizablePane
            storageKey="plan-graph-details"
            defaultWidth={380}
            min={300}
            max={560}
            maxShare={0.45}
            edge="left"
            label="Step details"
            className="ao-step-panel-pane"
          >
            {panel}
          </ResizablePane>
        ) : null}
      </div>
      <p className="small m-0 text-ink-muted" aria-live="polite">
        {path?.reason ??
          (showCritical
            ? criticalLine
            : "Point at a step to see what it waits for; click for details; double-click to open it.")}
      </p>
    </div>
  );
}
