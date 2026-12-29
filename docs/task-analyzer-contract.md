# Task Analyzer Contract (MVP)

## Purpose

Convert one IDEA objective into a validated, structured analysis that downstream planning and model-routing components can consume. This contract describes analysis of an objective; it does not create subtasks or assign agents.

## Input

The analyzer receives an existing task with:

- `task_id`: existing IDEA task identifier.
- `title`: required, non-empty objective title.
- `description`: optional additional context and constraints.

Only tasks whose existing `task_type` is `objective` may be analyzed by this operation. The existing `task_type` field remains reserved for `objective` / `subtask`; classification is stored separately.

## Output

A successful analysis returns a JSON object with this shape:

```json
{
  "schema_version": "1.0",
  "task_id": "objective-task-id",
  "objective_summary": "A concise restatement of the requested outcome.",
  "task_category": "software_development",
  "complexity": {
    "level": "medium",
    "score": 3,
    "reason": "Several implementation and verification steps are required."
  },
  "risk": {
    "level": "low",
    "reason": "No sensitive data or high-impact operation is involved.",
    "flags": []
  },
  "required_capabilities": [
    "coding",
    "testing"
  ],
  "expected_outcome": "A working Python calculator with tests.",
  "output_formats": [
    "source_code",
    "test_results"
  ],
  "resource_estimate": {
    "input_tokens": 1200,
    "output_tokens": 2500,
    "tool_calls": 2,
    "estimated_cost_usd": null,
    "notes": "Token and cost values are estimates, not guarantees."
  },
  "clarification_required": false,
  "clarification_questions": [],
  "assumptions": [],
  "confidence": 0.86
}
```

## Allowed values

- `task_category`: `software_development`, `research`, `writing`, `data_analysis`, `planning`, `design`, `general`.
- `complexity.level`: `low`, `medium`, `high`.
- `complexity.score`: integer 1–5.
- `risk.level`: `low`, `medium`, `high`.
- `required_capabilities`: zero or more of `coding`, `research`, `writing`, `data_analysis`, `planning`, `design`, `web_search`, `file_handling`, `tool_use`, `testing`.
- `output_formats`: zero or more of `plain_text`, `markdown`, `source_code`, `structured_data`, `report`, `spreadsheet`, `presentation`, `test_results`, `file_artifact`.

## Validation rules

1. `task_id` must match the requested objective.
2. All enum values must be from the allowed lists.
3. `complexity.score` must be between 1 and 5.
4. `confidence` must be between 0 and 1.
5. Required strings must not be empty.
6. If `clarification_required` is true, at least one clarification question must be present.
7. Resource estimates may be null when the provider cannot reasonably estimate them. Do not invent precise costs or token counts.
8. A malformed or invalid model response is a failed analysis; it must not advance the task to `analyzed`.

## Persistence and lifecycle

For the MVP, persist the complete validated analysis JSON in a new `task_analyses` table, alongside:

- unique analysis ID;
- task ID (foreign key);
- schema version;
- provider and model identifiers;
- creation timestamp.

The analyzer operation should save the analysis and transition the objective from `created` to `analyzed` in one SQLite transaction. If analysis or persistence fails, the transaction must roll back and the task must remain `created`.

A later analysis may replace the active analysis for an objective; preserve previous rows rather than overwriting them. The latest successful analysis is the one consumed by downstream MVP components.

## Explicit MVP boundaries

- No automatic objective decomposition in this component; that belongs to the Master Orchestrator.
- No agent assignment in this component.
- No model selection in this component; that belongs to the router.
- Resource estimates are advisory inputs to the router, not execution guarantees.
- Classification categories are independent of the objective/subtask hierarchy.
