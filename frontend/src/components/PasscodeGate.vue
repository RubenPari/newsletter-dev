<script setup lang="ts">
import { ref } from "vue";
import { loginWithPasscode } from "../api";

const emit = defineEmits<{
  authenticated: [];
}>();

const passcode = ref("");
const submitting = ref(false);
const errorMessage = ref<string | null>(null);

async function onSubmit() {
  if (!passcode.value.trim() || submitting.value) return;
  submitting.value = true;
  errorMessage.value = null;
  try {
    await loginWithPasscode(passcode.value);
    passcode.value = "";
    emit("authenticated");
  } catch (err) {
    errorMessage.value =
      err instanceof Error ? err.message : "Passcode non valido.";
  } finally {
    submitting.value = false;
  }
}
</script>

<template>
  <section class="gate-shell">
    <div class="gate-card">
      <p class="gate-kicker">RASSEGNA DEV</p>
      <h1 class="gate-title">Accesso riservato</h1>
      <p class="gate-subtitle">
        Inserisci il passcode personale per aprire la tua rassegna da daily.dev
        senza distrazioni.
      </p>

      <form class="gate-form" @submit.prevent="onSubmit">
        <label class="gate-label" for="passcode-input">Passcode</label>
        <input
          id="passcode-input"
          v-model="passcode"
          class="gate-input"
          type="password"
          autocomplete="current-password"
          placeholder="Inserisci il passcode…"
          required
        />

        <p v-if="errorMessage" class="gate-error" role="alert">
          {{ errorMessage }}
        </p>

        <button class="gate-submit" type="submit" :disabled="submitting">
          {{ submitting ? "Verifica in corso…" : "Entra" }}
        </button>
      </form>
    </div>
  </section>
</template>

<style scoped>
.gate-shell {
  min-height: 100vh;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: var(--space-6);
}

.gate-card {
  width: 100%;
  max-width: 420px;
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-lg);
  padding: var(--space-8);
  box-shadow: var(--shadow-card);
}

.gate-kicker {
  margin: 0 0 var(--space-2);
  font-size: 0.75rem;
  font-weight: 600;
  letter-spacing: 0.1em;
  color: var(--accent);
}

.gate-title {
  margin: 0 0 var(--space-2);
  font-family: var(--font-serif);
  font-size: 1.75rem;
  line-height: 1.2;
}

.gate-subtitle {
  margin: 0 0 var(--space-6);
  color: var(--text-secondary);
  font-size: 0.95rem;
}

.gate-form {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}

.gate-label {
  font-size: 0.875rem;
  font-weight: 600;
  color: var(--text-primary);
}

.gate-input {
  width: 100%;
  padding: 0.7rem 0.85rem;
  font-size: 1rem;
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-sm);
  background: var(--bg-canvas);
  color: var(--text-primary);
}

.gate-error {
  margin: 0;
  padding: var(--space-2) var(--space-3);
  border-radius: var(--radius-sm);
  background: var(--danger-bg);
  border: 1px solid var(--danger-border);
  color: var(--danger-text);
  font-size: 0.875rem;
}

.gate-submit {
  margin-top: var(--space-2);
  padding: 0.75rem 1rem;
  border: none;
  border-radius: var(--radius-sm);
  background: var(--accent);
  color: #ffffff;
  font-size: 0.95rem;
  font-weight: 600;
  cursor: pointer;
  transition: background-color 150ms ease;
}

.gate-submit:hover:not(:disabled) {
  background: var(--accent-hover);
}

.gate-submit:disabled {
  opacity: 0.65;
  cursor: wait;
}
</style>
