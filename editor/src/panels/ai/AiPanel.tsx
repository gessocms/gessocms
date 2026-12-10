// Placeholder for the AI tab (owned by a later issue). Sending is disabled for now.
export function AiPanel() {
  return (
    <form class="ai-form" onSubmit={(e) => e.preventDefault()}>
      <label class="sr-only" for="ai-prompt">Ask AI</label>
      <textarea id="ai-prompt" rows={4} placeholder="Describe a change" />
      <button type="submit" class="btn-ai" disabled>Send</button>
    </form>
  );
}
