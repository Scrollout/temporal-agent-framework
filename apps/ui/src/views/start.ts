// Start form (US1, FR-001, FR-002).
// DOM contract (tests/run.test.ts, tests/e2e/): a <form> with a <textarea name="prompt"> and a
// submit <button>; validation and server messages go to an element with role="alert".
import { isProblem, type Run, type RunsClient } from "../api/client.js";

export interface StartViewDeps {
  client: Pick<RunsClient, "start">;
  onStarted: (run: Run) => void;
}

export function mountStartView(root: HTMLElement, deps: StartViewDeps): void {
  const form = document.createElement("form");

  const label = document.createElement("label");
  label.textContent = "Prompt";
  const field = document.createElement("textarea");
  field.name = "prompt";
  field.rows = 6;
  label.append(field);

  const button = document.createElement("button");
  button.type = "submit";
  button.textContent = "Start run";

  const message = document.createElement("p");
  message.setAttribute("role", "alert");

  form.append(label, button, message);
  root.replaceChildren(form);

  let pending = false;

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (pending) return;
    const prompt = field.value;
    if (prompt.trim() === "") {
      message.textContent = "Enter a prompt.";
      return;
    }
    message.textContent = "";
    pending = true;
    button.disabled = true;
    void deps.client
      .start({ prompt })
      .then(
        (result) => {
          if (isProblem(result)) {
            message.textContent = result.detail ?? result.title;
            return;
          }
          deps.onStarted(result);
        },
        () => {
          message.textContent = "Cannot reach the server. Try again.";
        },
      )
      .finally(() => {
        pending = false;
        button.disabled = false;
      });
  });
}
