import { useMutation, useQueryClient } from "@tanstack/react-query";
import { decideApproval, type ApprovalScope } from "../../lib/api";

export interface DecideInput {
  id: string;
  choice: "allow" | "deny";
  scope?: ApprovalScope;
  message?: string | null;
}

/** Allow/deny a request. The runtime stores the decision before the agent hears it. */
export function useDecide() {
  const client = useQueryClient();
  return useMutation({
    meta: { success: "Decision sent" },
    mutationFn: ({ id, choice, scope = "once", message = null }: DecideInput) =>
      decideApproval(id, choice, scope, message),
    onSettled: () => void client.invalidateQueries(),
  });
}
