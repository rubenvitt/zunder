// Which board column a status lives in: a waiting question is work in progress, not a workflow step.

import type { TaskStatus } from "../sync/types";

/** The column a card of this status sits in: Rückfrage (feedback) lies in "In Arbeit". */
export function columnOf(status: TaskStatus): TaskStatus {
  return status === "feedback" ? "in_progress" : status;
}

/** The status after a move into `column`: a question stays a question while it stays in "In Arbeit". */
export function statusAfterMove(current: TaskStatus, column: TaskStatus): TaskStatus {
  return current === "feedback" && column === "in_progress" ? "feedback" : column;
}
