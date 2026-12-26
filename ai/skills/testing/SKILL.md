---
name: testing
description: The owner's rules for tests. Read before writing, moving, reviewing or deleting a test, choosing a test runner, mocking anything, or setting up a test database or browser test.
---

# Tests

A test protects behavior someone needs. Before you add one, name the failure it
would catch and check that no existing test, type or schema already catches it.
No new test is a fine answer. In the PR, say in one sentence what each new group
catches.

- Run the real code and take the expected result from the requirement. Do not
  test mock setup, private structure or source text.
- For a bug, show the test failing for the right reason, then passing.
- Look into every failure. Do not rerun hoping for green, and never skip, delete
  or weaken a check to get a pass. If it fails only under load, find the race and
  fix it; never create load to imitate it.
- When the claim is about the running app, verify it there.
- A review finding counts when something real can send that input: a request, a
  webhook, a user's file, a caller in the code. Otherwise it is a caveat. If one
  component needs a third round of fixes, ask whether it should exist.

## Use the framework

The stack is Vitest and, in Alchemy projects, `alchemy/Test` and Alchemy Domain.
Read its documentation for the feature you need before you write anything.

- **Browser or DOM:** Vitest Browser Mode with its Playwright provider. No
  `chromium.launch()`, no separate Playwright runner, no dev server started from
  a test. Upload a fixture as a `File` built in the test, from a `?raw` import or
  a `fetch` of a `?url` one, never by its path: Chromium would open the checkout
  on the external volume itself, where macOS can hold the read for hours.
- **No module mocks** (`vi.mock`, `vi.doMock`, `jest.mock`,
  `jest.unstable_mockModule`): they replace the imports production uses. Replace
  what you do not own at its interface: MSW for HTTP and WebSockets, a small typed
  collaborator passed in at the entry point, or a framework seam such as router
  context.
- **Server code:** Domain Stories and `testClient` for the model and its Api,
  `alchemy/Test` in local stack mode for Workers and deployed resources.
- **Custom harnesses need the owner's explicit yes.** If the framework cannot do
  it, say so and stop. One already in the repository is debt to migrate, not a
  pattern to extend.

## Test databases

- Run them natively. `docker buildx imagetools inspect <image>` must list the
  runner's architecture, and the platform comes from the job, never a literal
  `--platform`. Emulation was five times slower and timed out suites.
- Use the Docker Official Image or the upstream project's own. If upstream lacks
  the architecture, build a small image from the official base and the project's
  own packages. Never use an individual's rebuild.
- Migrate once into a template database in the framework's global setup, close
  every connection to it, then `CREATE DATABASE … TEMPLATE` per test or suite.
- `fsync=off`, `synchronous_commit=off` and `full_page_writes=off` are only for a
  server that is thrown away whole.
