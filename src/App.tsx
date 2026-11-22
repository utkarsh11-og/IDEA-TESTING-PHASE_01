import { useState } from "react";
import reactLogo from "./assets/react.svg";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";

function App() {
  const [greetMsg, setGreetMsg] = useState("");
  const [name, setName] = useState("");
  const [tables, setTables] = useState<string[]>([]);
  const [dbError, setDbError] = useState("");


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
