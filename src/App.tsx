import { useState, useRef } from "react";
import reactLogo from "./assets/react.svg";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";




interface Agent {
  id: string;
  name: string;
  role: string;
  status: string;
}


interface Task {
  id: string;
  title: string;
  description: string | null;
  task_type: string;
  parent_task_id: string | null;
  status: string;
  assigned_agent_id: string | null;
  created_at: string;
  updated_at: string;
}

interface TaskDependency {
  task_id: string;
  depends_on_task_id: string;
}



interface AgentTaskExecutionOutput {
  execution_id: string;
  task_id: string;
  agent_id: string;
  model_id: string;
  summary: string;
  artifact_ids: string[];
  recommendations: string[];
  task_status: string;
}

function getAllowedNextStatuses(status: string): string[] {
  switch (status) {
    case "created":
      return ["analyzed", "cancelled"];

    case "analyzed":
      return ["assigned", "cancelled", "failed"];

    case "assigned":
      return ["cancelled", "failed"];

    case "running":
      return [];

    case "verifying":
      return ["completed", "failed"];

    case "failed":
      return ["assigned", "cancelled"];

    default:
      return [];
  }
}



function App() {
  const [greetMsg, setGreetMsg] = useState("");
  const [name, setName] = useState("");
  const [tables, setTables] = useState<string[]>([]);
  const [dbError, setDbError] = useState("");
  const [agents, setAgents] = useState<Agent[]>([]);
  const [taskColumns, setTaskColumns] = useState<string[]>([]);
  const [taskColumnsError, setTaskColumnsError] = useState("");
  const [createdObjective, setCreatedObjective] = useState<Task | null>(null);
  const [createdSubtask, setCreatedSubtask] = useState<Task | null>(null);
  const [taskTitle, setTaskTitle] = useState("");
  const [taskDescription, setTaskDescription] = useState("");
  const [subtaskTitle, setSubtaskTitle] = useState("");
  const [taskError, setTaskError] = useState("");
  const [tasks, setTasks] = useState<Task[]>([]);
  const [tasksError, setTasksError] = useState("");
  const [selectedAgents, setSelectedAgents] = useState<Record<string, string>>({});
  const [, setAssignmentError] = useState("");
  const [, setAssignmentMessage] = useState("");
  const [dependencies, setDependencies] = useState<TaskDependency[]>([]);
  const [selectedDependencies, setSelectedDependencies] = useState<Record<string, string>>({});
  const [dependencyError, setDependencyError] = useState("");
  const [dependencyMessage, setDependencyMessage] = useState("");
  const [selectedStatuses, setSelectedStatuses] = useState<Record<string, string>>({});
  const [statusError, setStatusError] = useState("");
  const [statusMessage, setStatusMessage] = useState("");

  const activeExecutionRef = useRef<string | null>(null);

  const [executingTaskId, setExecutingTaskId] =
    useState<string | null>(null);

  const [executionResults, setExecutionResults] =
    useState<Record<string, AgentTaskExecutionOutput | undefined>>({});

  const [executionErrors, setExecutionErrors] =
    useState<Record<string, string>>({});






  async function greet() {
    // Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
    setGreetMsg(await invoke("greet", { name }));
  }

  async function checkDatabase() {
  try {
    const result = await invoke<string[]>("get_database_tables");
    setTables(result);
    setDbError("");
  } catch (error) {
    setDbError(String(error));
  }
}

async function loadAgents() {
  try {
    const result = await invoke<Agent[]>("get_agents");
    setAgents(result);
  } catch (error) {
    console.error("Failed to load agents:", error);
  }
}


async function createObjective() {
  try {
    setTaskError("");

    const result = await invoke<Task>("create_task", {
      title: taskTitle,
      description: taskDescription || null,
      taskType: "objective",
      parentTaskId: null,
    });

    setCreatedObjective(result);
    setCreatedSubtask(null);

    console.log("Objective created:", result);
  } catch (error) {
    setTaskError(String(error));
  }
}

async function createSubtask() {
  if (!createdObjective) {
    setTaskError("Create an objective first.");
    return;
  }

  try {
    setTaskError("");

    const result = await invoke<Task>("create_task", {
      title: subtaskTitle,
      description: null,
      taskType: "subtask",
      parentTaskId: createdObjective.id,
    });

    setCreatedSubtask(result);

    console.log("Subtask created:", result);
  } catch (error) {
    setTaskError(String(error));
  }
}


async function loadTasks() {
  try {
    setTasksError("");

    const result = await invoke<Task[]>("get_tasks");

    setTasks(result);

  } catch (error) {
    setTasksError(String(error));
  }
}

  async function verifyObjective(taskId: string) {
    if (activeExecutionRef.current !== null) {
      return;
    }

    activeExecutionRef.current = taskId;
    setExecutingTaskId(taskId);

    setStatusMessage("Master is reviewing the objective...");

    try {
      const result = await invoke<{
        objective_status: string;
        approved_count: number;
        rejected_count: number;
        correction_tasks: string[];
      }>("verify_objective", { taskId });

      if (result.objective_status === "completed") {
        setStatusMessage(
            `Objective approved. ${result.approved_count} artifacts approved.`
        );
      } else {
        setStatusMessage(
            `Master requested corrections. ` +
            `${result.rejected_count} artifacts rejected. ` +
            `${result.correction_tasks.length} tasks requeued. ` +
            `Click Run Objective to execute corrections.`
        );
      }
    } catch (error) {
      setStatusMessage(
          `Verification failed: ${String(error)}`
      );
    } finally {
      try {
        await loadTasks();
      } finally {
        activeExecutionRef.current = null;
        setExecutingTaskId(null);
      }
    }
  }

  async function runObjective(taskId: string) {
    if (activeExecutionRef.current !== null) {
      return;
    }



    activeExecutionRef.current = taskId;
    setExecutingTaskId(taskId);

    setStatusMessage(
        "Master is automatically executing the objective..."
    );

    try {
      const results = await invoke<AgentTaskExecutionOutput[]>(
          "run_objective",
          { taskId }
      );

      setExecutionResults((current) => {
        const updated = { ...current };

        for (const result of results) {
          updated[result.task_id] = {
            ...result,
            task_status: "completed",
          };
        }

        return updated;
      });

      setStatusMessage(
          `${results.length} subtasks executed successfully. ` +
          "Objective awaiting final verification."
      );

    } catch (error) {
      setStatusMessage(
          `Objective execution failed: ${String(error)}`
      );

    } finally {
      try {
        await loadTasks();
      } finally {
        activeExecutionRef.current = null;
        setExecutingTaskId(null);
      }
    }
  }

async function assignTask(taskId: string) {
  const agentId = selectedAgents[taskId];

  if (!agentId) {
    setAssignmentError("Please select an agent first.");
    setAssignmentMessage("");
    return;
  }

  try {
    setAssignmentError("");
    setAssignmentMessage("");

    const updatedTask = await invoke<Task>("assign_task", {
      taskId,
      agentId,
    });

    setTasks((currentTasks) =>
      currentTasks.map((task) =>
        task.id === updatedTask.id ? updatedTask : task
      )
    );

    const agentName =
      agents.find((agent) => agent.id === agentId)?.name ?? agentId;

    setAssignmentMessage(
      `Task "${updatedTask.title}" successfully assigned to ${agentName}.`
    );
  } catch (error) {
    setAssignmentError(String(error));
  }
}




async function updateTaskStatus(taskId: string) {
  const newStatus = selectedStatuses[taskId];

  if (!newStatus) {
    setStatusError("Please select a status first.");
    setStatusMessage("");
    return;
  }

  try {
    setStatusError("");
    setStatusMessage("");

    const updatedTask = await invoke<Task>("update_task_status", {
      taskId,
      newStatus,
    });

    setTasks((currentTasks) =>
      currentTasks.map((task) =>
        task.id === updatedTask.id ? updatedTask : task
      )
    );

    setSelectedStatuses((current) => ({
      ...current,
      [taskId]: "",
    }));

    setStatusMessage(
      `Task "${updatedTask.title}" status updated to ${updatedTask.status}.`
    );
  } catch (error) {
    setStatusError(String(error));
    setStatusMessage("");
  }
}




async function loadDependencies() {
  try {
    setDependencyError("");

    const result = await invoke<TaskDependency[]>(
      "get_task_dependencies"
    );

    setDependencies(result);
  } catch (error) {
    setDependencyError(String(error));
  }
}

async function addDependency(taskId: string) {
  const prerequisiteId = selectedDependencies[taskId];

  if (!prerequisiteId) {
    setDependencyError("Please select a prerequisite task.");
    setDependencyMessage("");
    return;
  }

  try {
    setDependencyError("");
    setDependencyMessage("");

    const result = await invoke<TaskDependency>(
      "add_task_dependency",
      {
        taskId,
        dependsOnTaskId: prerequisiteId,
      }
    );

    setDependencies((current) => [...current, result]);

    const prerequisiteName =
      tasks.find((task) => task.id === prerequisiteId)?.title
      ?? prerequisiteId;

    setDependencyMessage(
      `Dependency added: "${prerequisiteName}" must finish first.`
    );

    setSelectedDependencies((current) => ({
      ...current,
      [taskId]: "",
    }));
  } catch (error) {
    setDependencyError(String(error));
    setDependencyMessage("");
  }
}







async function checkTaskColumns() {
  try {
    const result = await invoke<string[]>("get_task_columns");
    setTaskColumns(result);
    setTaskColumnsError("");
  } catch (error) {
    setTaskColumnsError(String(error));
  }
}

  async function generateExecutionPlan(taskId: string) {
    // Reuse the existing execution guard.
    if (activeExecutionRef.current !== null) {
      return;
    }

    activeExecutionRef.current = taskId;
    setExecutingTaskId(taskId);
    setStatusMessage("Master is generating an execution plan...");

    try {
      const result = await invoke<
          {
            key: string;
            task_id: string;
            agent_id: string;
          }[]
      >(
          "plan_objective",
          { taskId }
      );

      setStatusMessage(
          `Master successfully created ${result.length} subtasks.`
      );

    } catch (error) {
      setStatusMessage(`Master planning failed: ${String(error)}`);

    } finally {
      try {
        await loadTasks();
      } finally {
        activeExecutionRef.current = null;
        setExecutingTaskId(null);
      }
    }
  }



  async function executeTask(taskId: string) {
    if (activeExecutionRef.current !== null) {
      return;
    }

    activeExecutionRef.current = taskId;
    setExecutingTaskId(taskId);

    setExecutionErrors((current) => ({
      ...current,
      [taskId]: "",
    }));

    setExecutionResults((current) => ({
      ...current,
      [taskId]: undefined,
    }));

    try {
      const result = await invoke<AgentTaskExecutionOutput>(
        "execute_agent_task",
        { taskId }
      );

      setExecutionResults((current) => ({
        ...current,
        [taskId]: result,
      }));

    } catch (error) {
      setExecutionErrors((current) => ({
        ...current,
        [taskId]: String(error),
      }));

    } finally {
      await loadTasks();

      setSelectedStatuses((current) => ({
        ...current,
        [taskId]: "",
      }));

      activeExecutionRef.current = null;
      setExecutingTaskId(null);
    }
  }

  return (
    <main className="container">
      <h1>Welcome to Tauri + React</h1>

      <div className="row">
        <a href="https://vite.dev" target="_blank">
          <img src="/vite.svg" className="logo vite" alt="Vite logo" />
        </a>
        <a href="https://tauri.app" target="_blank">
          <img src="/tauri.svg" className="logo tauri" alt="Tauri logo" />
        </a>
        <a href="https://react.dev" target="_blank">
          <img src={reactLogo} className="logo react" alt="React logo" />
        </a>
      </div>
      <p>Click on the Tauri, Vite, and React logos to learn more.</p>



        <section>
  <h2>IDEA Agent Registry</h2>

  <button onClick={loadAgents}>
    Load Agents
  </button>

  {agents.map((agent) => (
    <div key={agent.id}>
      <h3>{agent.name}</h3>
      <p>ID: {agent.id}</p>
      <p>Role: {agent.role}</p>
      <p>Status: {agent.status}</p>
    </div>
  ))}
</section>

        <section>
  <h2>IDEA Database Health</h2>

  <button onClick={checkDatabase}>
    Check Database
  </button>

  {dbError && <p>Database error: {dbError}</p>}

  <ul>
    {tables.map((table) => (
      <li key={table}>{table}</li>
    ))}
  </ul>


  <section>
  <h2>Task Database Schema</h2>

  <button onClick={checkTaskColumns}>
    Verify Task Columns
  </button>

  {taskColumnsError && (
    <p>Schema error: {taskColumnsError}</p>
  )}

  <ul>
    {taskColumns.map((column) => (
      <li key={column}>{column}</li>
    ))}
  </ul>

  {taskColumns.includes("task_type") &&
   taskColumns.includes("parent_task_id") && (
    <p>Task hierarchy migration verified successfully!</p>
  )}
</section>


<section>
  <h2>IDEA Task Creation Test</h2>

  <h3>Create Main Objective</h3>

  <input
    value={taskTitle}
    onChange={(e) => setTaskTitle(e.currentTarget.value)}
    placeholder="Enter objective title..."
  />

  <input
    value={taskDescription}
    onChange={(e) => setTaskDescription(e.currentTarget.value)}
    placeholder="Enter objective description..."
  />

  <button onClick={createObjective}>
    Create Objective
  </button>

  {createdObjective && (
    <div>
      <h3>Objective Created!</h3>
      <p>ID: {createdObjective.id}</p>
      <p>Title: {createdObjective.title}</p>
      <p>Type: {createdObjective.task_type}</p>
      <p>Status: {createdObjective.status}</p>
    </div>
  )}

  <hr />

  <h3>Create Subtask</h3>

  <input
    value={subtaskTitle}
    onChange={(e) => setSubtaskTitle(e.currentTarget.value)}
    placeholder="Enter subtask title..."
  />

  <button
    onClick={createSubtask}
    disabled={!createdObjective}
  >
    Create Subtask
  </button>

  {createdSubtask && (
    <div>
      <h3>Subtask Created!</h3>
      <p>ID: {createdSubtask.id}</p>
      <p>Title: {createdSubtask.title}</p>
      <p>Type: {createdSubtask.task_type}</p>
      <p>Parent ID: {createdSubtask.parent_task_id}</p>
      <p>Status: {createdSubtask.status}</p>
    </div>
  )}

  {taskError && (
    <p style={{ color: "red" }}>{taskError}</p>
  )}
</section>



  <section>
  <h2>IDEA Task Registry</h2>

  <button onClick={loadTasks}>
    Load Stored Tasks
  </button>

  <button onClick={loadDependencies}>
  Load Stored Dependencies
  </button>

  {tasksError && (
    <p style={{ color: "red" }}>
      {tasksError}
    </p>
  )}

  {dependencyError && (
  <p style={{ color: "red" }}>
    Dependency Error: {dependencyError}
  </p>
)}

{dependencyMessage && (
  <p style={{ color: "green" }}>
    {dependencyMessage}
  </p>
)}

{statusError && (
  <p style={{ color: "red" }}>
    Status Error: {statusError}
  </p>
)}

{statusMessage && (
  <p style={{ color: "green" }}>
    {statusMessage}
  </p>
)}



<fieldset
  disabled={executingTaskId !== null}
  style={{ border: "none", padding: 0, margin: 0, minWidth: 0 }}
>
{tasks.map((task) => (
  <div key={task.id}>
    <h3>{task.title}</h3>

    <p>ID: {task.id}</p>
    <p>Type: {task.task_type}</p>
    <p>Status: {task.status}</p>

    <p>
      Parent ID: {task.parent_task_id ?? "None"}
    </p>

    <p>
      Assigned Agent: {
        agents.find(
          (agent) => agent.id === task.assigned_agent_id
        )?.name ?? task.assigned_agent_id ?? "Unassigned"
      }
    </p>
    {task.task_type === "objective" && (
        <div aria-busy={executingTaskId === task.id}>
          <h4>Master Orchestrator</h4>

          <button
              type="button"
              onClick={() => generateExecutionPlan(task.id)}
              disabled={
                  task.status !== "created" ||
                  executingTaskId !== null ||
                  tasks.some(
                      (item) => item.parent_task_id === task.id
                  )
              }
          >
            {executingTaskId === task.id
                ? "Generating Plan..."
                : "Generate Execution Plan"}
          </button>

          <button
              type="button"
              onClick={() => runObjective(task.id)}
              disabled={
                  (task.status !== "analyzed" &&
                      task.status !== "failed") ||
                  executingTaskId !== null
              }
          >
            {executingTaskId === task.id
                ? "Running Objective..."
                : task.status === "failed"
                    ? "Retry Objective"
                    : "Run Objective"}
          </button>

          <button
              type="button"
              onClick={() => verifyObjective(task.id)}
              disabled={
                  task.status !== "verifying" ||
                  executingTaskId !== null
              }
          >
            Verify Objective
          </button>
          

          {executingTaskId === task.id && (
              <p role="status">
                {task.status === "created"
  ? "Master is generating the execution plan."
  : "Master is coordinating agent execution. Please wait."}
              </p>
          )}
        </div>
    )}

    {task.task_type === "subtask" && (
      <div aria-busy={executingTaskId === task.id}>
        <h4>Agent Runtime</h4>


        <button
          type="button"
          onClick={() => executeTask(task.id)}
          disabled={
            task.status !== "assigned" ||
            !task.assigned_agent_id ||
            executingTaskId !== null
          }
        >
          {executingTaskId === task.id
            ? "Executing..."
            : "Execute Task"}
        </button>

        {executingTaskId === task.id && (
          <p role="status">
            Agent execution in progress. Please wait.
          </p>
        )}

        {executionErrors[task.id] && (
          <p role="alert" style={{ color: "red" }}>
            {executionErrors[task.id]}
          </p>
        )}

        {executionResults[task.id] && (
          <div>
            <h4>Execution Result</h4>

            <p>
              Execution ID: {executionResults[task.id]?.execution_id}
            </p>

            <p>
              Model: {executionResults[task.id]?.model_id}
            </p>

            <p>
              Summary: {executionResults[task.id]?.summary}
            </p>

            <p>
              Artifacts generated: {
                executionResults[task.id]?.artifact_ids.length
              }
            </p>

            <p>
              Task status: {executionResults[task.id]?.task_status}
            </p>

            {executionResults[task.id]?.recommendations.map(
              (recommendation, index) => (
                <p key={index}>{recommendation}</p>
              )
            )}
          </div>
        )}
      </div>
    )}

    {task.task_type === "subtask" && (
      <div>
        <h4>Assign Subtask</h4>


<div>
  <h4>Task Status Management</h4>

  <select
    value={selectedStatuses[task.id] ?? ""}
    onChange={(e) => {
      const nextStatus = e.target.value;

      setSelectedStatuses((current) => ({
        ...current,
        [task.id]: nextStatus,
      }));
    }}
    disabled={getAllowedNextStatuses(task.status).length === 0}
  >
    <option value="">Select next status</option>

    {getAllowedNextStatuses(task.status).map((status) => (
      <option key={status} value={status}>
        {status}
      </option>
    ))}
  </select>

  <button
    onClick={() => updateTaskStatus(task.id)}
    disabled={
      !getAllowedNextStatuses(task.status).includes(
        selectedStatuses[task.id] ?? ""
      )
    }
  >
    Update Status
  </button>

</div>


        
<select
  value={selectedAgents[task.id] ?? ""}
  onChange={(e) => {
    const selectedAgentId = e.target.value;

    setSelectedAgents((current) => ({
      ...current,
      [task.id]: selectedAgentId,
    }));
  }}
>
  <option value="">Select an agent</option>

  {agents
    .filter((agent) => agent.status === "active")
    .map((agent) => (
      <option key={agent.id} value={agent.id}>
        {agent.name} — {agent.role}
      </option>
    ))}
</select>


        <button
          onClick={() => assignTask(task.id)}
          disabled={
            !["created", "analyzed", "assigned"].includes(task.status)
          }
        >
          Assign Agent
        </button>
      </div>
    )}



{task.task_type === "subtask" && (
  <div>
    <h4>Task Dependencies</h4>

    <p>This task must wait for:</p>

    {dependencies
      .filter((dependency) => dependency.task_id === task.id)
      .map((dependency) => {
        const prerequisite = tasks.find(
          (item) => item.id === dependency.depends_on_task_id
        );

        return (
          <p key={dependency.depends_on_task_id}>
            • {prerequisite?.title ?? dependency.depends_on_task_id}
          </p>
        );
      })}

    {!dependencies.some(
      (dependency) => dependency.task_id === task.id
    ) && <p>No dependencies added.</p>}

    <select
      value={selectedDependencies[task.id] ?? ""}
      onChange={(e) => {
        const prerequisiteId = e.target.value;

        setSelectedDependencies((current) => ({
          ...current,
          [task.id]: prerequisiteId,
        }));
      }}
    >
      <option value="">Select prerequisite task</option>

      {tasks
        .filter((candidate) =>
          candidate.task_type === "subtask" &&
          candidate.id !== task.id &&
          candidate.parent_task_id === task.parent_task_id &&
          !dependencies.some(
            (dependency) =>
              dependency.task_id === task.id &&
              dependency.depends_on_task_id === candidate.id
          )
        )
        .map((candidate) => (
          <option key={candidate.id} value={candidate.id}>
            {candidate.title}
          </option>
        ))}
    </select>

    <button
      onClick={() => addDependency(task.id)}
      disabled={!selectedDependencies[task.id]}
    >
      Add Dependency
    </button>
  </div>
)}


    <hr />
  </div>
))}


</fieldset>

  <p>Total tasks: {tasks.length}</p>
</section>




  {tables.length > 0 && (
    <p>Database connected successfully!</p>
  )}
</section>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          greet();
        }}
      >
        <input
          id="greet-input"
          onChange={(e) => setName(e.currentTarget.value)}
          placeholder="Enter a name..."
        />
        <button type="submit">Greet</button>
      </form>
      <p>{greetMsg}</p>
    </main>

    
  );
}

export default App;
