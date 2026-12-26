import { useApp } from "../../app/store";
import { PageHeader, Spacer, Title } from "../../components/aaop/Layout";
import type { Project } from "../../lib/api";
import { homePath } from "../../lib/format";
import { ApprovalRulesCard } from "../approvals/ApprovalRulesCard";
import { ObservationCard } from "./ObservationCard";
import { SandboxCard } from "./SandboxCard";
import { VerificationPresets } from "./VerificationPresets";
import { WorktreeSetupCard } from "./WorktreeSetupCard";

/**
 * A project's settings, on their own screen so the project page keeps to everyday work
 * (tasks, worktrees, sessions). Each card saves itself.
 */
export function ProjectSettingsPage({ project }: { project: Project }) {
  const navigate = useApp((s) => s.navigate);
  return (
    <>
      <PageHeader>
        <button
          type="button"
          className="ao-link"
          onClick={() => navigate({ name: "projects", projectId: project.id })}
        >
          ← {project.name}
        </button>
        <span className="small text-ink-faint">/</span>
        <Title>Settings</Title>
        <span className="mono-small truncate text-ink-faint">{homePath(project.rootPath)}</span>
        <Spacer />
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="flex max-w-[860px] flex-col gap-6 p-6">
          {project.isGit ? <WorktreeSetupCard project={project} /> : null}
          <VerificationPresets projectId={project.id} />
          <ObservationCard project={project} />
          <SandboxCard projectId={project.id} />
          <ApprovalRulesCard projectId={project.id} />
        </div>
      </div>
    </>
  );
}
