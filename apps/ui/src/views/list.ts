// Run list (US3, FR-007a): the runs of the user, newest first, with id, state, and start time.
// DOM contract (tests/list.test.ts, tests/e2e/cross_client.spec.ts): a <table> with one row per
// run; each row has a link with the run id as text to "#/runs/{id}", the state, and the start
// time in a <time datetime="ISO">. No runs: a message and a link "Start a new run" to "#/".
// More pages: a button "More runs" (cursor paging). Messages go to role="alert".
// Open by ID (T133, FR-007a): a <form> with a field "Run ID" and a button "Open run" goes to
// "#/runs/{id}" (trimmed, URL-encoded). A blank id shows "Enter a run ID.". The view does not
// check the id format: for an unknown id the run view shows the API's not-found message.
// Data comes from GET {baseUrl}/v1/runs (RunPage, or a declared 400 or 500 Problem whose detail
// is shown). After a Problem or a network error for a later page, "More runs" stays and retries
// the same cursor. After a failed first page (Problem or network error), a button "Try again"
// loads the first page again; it goes away when the first page loads (T207, FR-007c).
// The API returns newest first; the view does not sort.
import { isProblem, type RunSummary, type RunsClient } from "../api/client.js";

export interface ListViewDeps {
  client: Pick<RunsClient, "list">;
}

export interface ListViewHandle {
  dispose(): void;
}

function row(run: RunSummary): HTMLTableRowElement {
  const tr = document.createElement("tr");

  const idCell = document.createElement("td");
  const link = document.createElement("a");
  link.href = `#/runs/${encodeURIComponent(run.id)}`;
  link.textContent = run.id;
  idCell.append(link);

  const stateCell = document.createElement("td");
  stateCell.textContent = run.state;

  const timeCell = document.createElement("td");
  const time = document.createElement("time");
  time.dateTime = run.createdAt.toISOString();
  time.textContent = run.createdAt.toLocaleString();
  timeCell.append(time);

  tr.append(idCell, stateCell, timeCell);
  return tr;
}

function openForm(onBlank: () => void): HTMLFormElement {
  const form = document.createElement("form");
  const label = document.createElement("label");
  label.htmlFor = "run-id";
  label.textContent = "Run ID";
  const field = document.createElement("input");
  field.id = "run-id";
  field.name = "runId";
  field.type = "text";
  field.autocomplete = "off";
  field.spellcheck = false;
  const open = document.createElement("button");
  open.type = "submit";
  open.textContent = "Open run";
  form.append(label, " ", field, " ", open);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const id = field.value.trim();
    if (id === "") {
      onBlank();
      field.focus();
      return;
    }
    window.location.hash = `#/runs/${encodeURIComponent(id)}`;
  });
  return form;
}

export function mountListView(root: HTMLElement, deps: ListViewDeps): ListViewHandle {
  const heading = document.createElement("h1");
  heading.textContent = "Runs";

  const table = document.createElement("table");
  const head = table.createTHead().insertRow();
  for (const title of ["Run", "State", "Started"]) {
    const th = document.createElement("th");
    th.scope = "col";
    th.textContent = title;
    head.append(th);
  }
  const body = table.createTBody();
  table.hidden = true;

  const empty = document.createElement("p");
  empty.append("No runs yet. ");
  const newRun = document.createElement("a");
  newRun.href = "#/";
  newRun.textContent = "Start a new run";
  empty.append(newRun);
  empty.hidden = true;

  const alert = document.createElement("p");
  alert.setAttribute("role", "alert");

  const more = document.createElement("button");
  more.type = "button";
  more.textContent = "More runs";

  const retry = document.createElement("button");
  retry.type = "button";
  retry.textContent = "Try again";

  const form = openForm(() => {
    alert.textContent = "Enter a run ID.";
  });

  root.replaceChildren(heading, form, table, empty, alert);

  let disposed = false;
  let loading = false;
  let nextCursor: string | undefined;

  const load = (cursor: string | undefined): void => {
    if (loading) return;
    loading = true;
    more.disabled = true;
    retry.disabled = true;
    deps.client
      .list(cursor === undefined ? {} : { cursor })
      .then(
        (page) => {
          if (disposed) return;
          if (isProblem(page)) {
            alert.textContent = page.detail ?? page.title;
            if (cursor === undefined) offerRetry();
            return;
          }
          alert.textContent = "";
          retry.remove();
          body.append(...page.items.map(row));
          nextCursor = page.nextCursor;
          const hasRows = body.rows.length > 0;
          table.hidden = !hasRows;
          empty.hidden = hasRows;
          if (nextCursor === undefined) more.remove();
          else if (!more.isConnected) alert.before(more);
        },
        () => {
          if (disposed) return;
          if (cursor === undefined) {
            alert.textContent = "Cannot load the runs. Try again.";
            offerRetry();
          } else {
            alert.textContent = "Cannot load more runs. Try again.";
          }
        },
      )
      .finally(() => {
        loading = false;
        more.disabled = false;
        retry.disabled = false;
      });
  };

  const offerRetry = (): void => {
    if (!retry.isConnected) alert.before(retry);
  };

  retry.addEventListener("click", () => {
    load(undefined);
  });

  more.addEventListener("click", () => {
    load(nextCursor);
  });

  load(undefined);

  return {
    dispose(): void {
      disposed = true;
    },
  };
}
