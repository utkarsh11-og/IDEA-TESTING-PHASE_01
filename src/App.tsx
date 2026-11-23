import { useState } from "react";
import reactLogo from "./assets/react.svg";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";




interface Agent {
  id: string;
  name: string;
  role: string;
  status: string;
}



function App() {
  const [greetMsg, setGreetMsg] = useState("");
  const [name, setName] = useState("");
  const [tables, setTables] = useState<string[]>([]);
  const [dbError, setDbError] = useState("");
  const [agents, setAgents] = useState<Agent[]>([]);
  const [taskColumns, setTaskColumns] = useState<string[]>([]);
  const [taskColumnsError, setTaskColumnsError] = useState("");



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

async function checkTaskColumns() {
  try {
    const result = await invoke<string[]>("get_task_columns");
    setTaskColumns(result);
    setTaskColumnsError("");
  } catch (error) {
    setTaskColumnsError(String(error));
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

      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          greet();
        }}
      >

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



  {tables.length > 0 && (
    <p>Database connected successfully!</p>
  )}
</section>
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
