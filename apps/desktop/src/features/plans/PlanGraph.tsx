import {
  Background,
  Controls,
  Handle,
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
import { StatusBadge } from "../../components/aaop/Status";
import type { PlanDetail, PlanStep } from "../../lib/api";
import { blockers, layoutPlan, STEP_H, STEP_W } from "./graphLayout";

type StepData = { step: PlanStep; dim: boolean; hot: boolean };
type MilestoneData = { name: string; index: number; faded: boolean; dim: boolean };

function StepNode({ data }: NodeProps<Node<StepData, "step">>) {
  const s = data.step;
  return (
    <div
      className="ao-graph-step"
      data-dim={data.dim || undefined}
      data-hot={data.hot || undefined}
      style={{ width: STEP_W, height: STEP_H }}
      title={`${s.key}: ${s.title}${s.statusReason ? `\n${s.statusReason}` : ""}`}
    >
      <Handle type="target" position={Position.Left} isConnectable={false} />
      <div className="flex min-w-0 items-center gap-1.5">
        <StatusBadge status={s.status} iconOnly reason={s.statusReason ?? undefined} />
        <span className="mono small truncate text-ink-faint">{s.key}</span>
        <span className="flex-1" />
        {s.autoRetriesUsed > 0 ? (
          <span className="small text-ink-faint">retry {s.autoRetriesUsed}</span>
        ) : null}
        {s.review?.verdict === "approve" ? (
          <span className="small text-ink-faint">reviewed</span>
        ) : null}
      </div>
      <div className="small truncate">{s.title}</div>
      <Handle type="source" position={Position.Right} isConnectable={false} />
    </div>
  );
}

function MilestoneNode({ data }: NodeProps<Node<MilestoneData, "milestone">>) {
  return (
    <div className="ao-graph-milestone" data-faded={data.faded || undefined}>
      <span className="label truncate" title={data.name}>
        {data.index + 1}. {data.name}
        {data.faded ? " · done in an earlier round" : ""}
      </span>
    </div>
  );
}

const nodeTypes = { step: StepNode, milestone: MilestoneNode };

/**
 * The plan as a graph: milestones stacked, steps placed by their dependencies. Hovering or
 * clicking a step lights the unfinished steps it waits for and says why (read-only).
 */
export function PlanGraph({
  plan,
  onOpen,
}: {
  plan: PlanDetail;
  onOpen: (step: PlanStep) => void;
}) {
  const layout = useMemo(() => layoutPlan(plan), [plan]);
  const [hover, setHover] = useState<string | null>(null);
  const [pinned, setPinned] = useState<string | null>(null);
  const focus = hover ?? pinned;
  const path = useMemo(() => (focus ? blockers(plan, focus) : null), [plan, focus]);

  const nodes = useMemo<Node[]>(() => {
    const lit = (id: string) => !path || id === focus || path.ids.has(id);
    return [
      ...layout.milestones.map<Node<MilestoneData, "milestone">>((m) => ({
        id: `m:${m.id}`,
        type: "milestone",
        position: { x: m.x, y: m.y },
        data: { name: m.name, index: m.index, faded: m.faded, dim: Boolean(path) },
        style: { width: m.width, height: m.height },
        draggable: false,
        selectable: false,
        zIndex: 0,
      })),
      ...layout.steps.map<Node<StepData, "step">>((s) => ({
        id: s.id,
        type: "step",
        parentId: `m:${s.milestoneId}`,
        extent: "parent",
        position: { x: s.x, y: s.y },
        data: { step: s.step, dim: !lit(s.id), hot: Boolean(path?.ids.has(s.id)) },
        draggable: false,
        zIndex: 1,
      })),
    ];
  }, [layout, path, focus]);

  const edges = useMemo<Edge[]>(
    () =>
      layout.edges.map((e) => {
        const hot = path?.edges.has(e.id) ?? false;
        return {
          id: e.id,
          source: e.source,
          target: e.target,
          type: "smoothstep",
          animated: hot,
          className: hot ? "ao-graph-edge-hot" : path ? "ao-graph-edge-dim" : "",
          zIndex: 2,
        };
      }),
    [layout, path],
  );

  // Start readable at the top left: fit the width, but never so small that text cannot be
  // read; the user pans for the rest. Refit when the box changes size.
  const box = useRef<HTMLDivElement>(null);
  const flow = useRef<ReactFlowInstance | null>(null);
  const contentWidth = Math.max(0, ...layout.milestones.map((m) => m.x + m.width));
  const place = () => {
    const el = box.current;
    if (!el || !flow.current || el.clientWidth === 0) return;
    const zoom = Math.min(1, Math.max(0.6, (el.clientWidth - 32) / Math.max(1, contentWidth)));
    void flow.current.setViewport({ x: 16, y: 16, zoom });
  };
  const placeRef = useRef(place);
  useEffect(() => {
    placeRef.current = place;
  });
  useEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => placeRef.current());
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const stepOf = (id: string) => plan.steps.find((s) => s.id === id);
  if (plan.steps.length === 0) return <p className="small m-0 text-ink-muted">No steps yet.</p>;
  return (
    <div className="flex flex-none flex-col gap-2">
      <div ref={box} className="ao-graph" aria-label="Plan graph" role="figure">
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={nodeTypes}
          nodesDraggable={false}
          nodesConnectable={false}
          elementsSelectable={false}
          onInit={(instance) => {
            flow.current = instance;
            placeRef.current();
          }}
          minZoom={0.2}
          maxZoom={1.6}
          proOptions={{ hideAttribution: true }}
          onNodeMouseEnter={(_, n) => (n.type === "step" ? setHover(n.id) : undefined)}
          onNodeMouseLeave={() => setHover(null)}
          onNodeClick={(_, n) =>
            n.type === "step" ? setPinned((p) => (p === n.id ? null : n.id)) : setPinned(null)
          }
          onPaneClick={() => setPinned(null)}
          onNodeDoubleClick={(_, n) => {
            const s = n.type === "step" ? stepOf(n.id) : undefined;
            if (s) onOpen(s);
          }}
        >
          <Background gap={24} size={1} />
          <Controls showInteractive={false} />
          <MiniMap
            pannable
            zoomable
            ariaLabel="Overview of the plan graph"
            bgColor="var(--bg-200)"
            maskColor="color-mix(in srgb, var(--bg-300) 55%, transparent)"
            nodeColor="var(--line-strong)"
            style={{ width: 160, height: 110 }}
          />
        </ReactFlow>
      </div>
      <p className="small m-0 text-ink-muted" aria-live="polite">
        {path?.reason ??
          "Point at a step to see what it waits for; click to keep it lit; double-click to open it."}
      </p>
    </div>
  );
}
