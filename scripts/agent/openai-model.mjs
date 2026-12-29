import { readFile } from "node:fs/promises";
import { previewInfo } from "./artifacts.mjs";

function imageContent(preview) {
  return readFile(preview.path).then((bytes) => ({
    type: "input_image",
    image_url: `data:image/png;base64,${bytes.toString("base64")}`,
    detail: "auto",
  }));
}

/** Optional Responses adapter. Raw provider conversation items stay in memory. */
export class OpenAIModel {
  constructor({
    model,
    apiKey = process.env.OPENAI_API_KEY,
    fetchImpl = fetch,
  }) {
    if (!model)
      throw new Error(
        "Set --model or EXTENTS_AGENT_MODEL to a model supporting vision and function calling",
      );
    if (!apiKey)
      throw new Error(
        "Set OPENAI_API_KEY locally before running; --prepare-only needs no key",
      );
    this.model = model;
    this.apiKey = apiKey;
    this.fetch = fetchImpl;
    this.input = [];
  }

  async respond(event, { signal } = {}) {
    if (event.type === "start") {
      this.instructions = event.instructions;
      this.tools = event.tools;
      this.input.push({
        role: "user",
        content: [
          {
            type: "input_text",
            text: JSON.stringify({
              instruction: event.instruction,
              baseline: previewInfo(event.preview),
            }),
          },
          await imageContent(event.preview),
        ],
      });
    } else if (event.type === "tool_result") {
      const output = [
        { type: "input_text", text: JSON.stringify(event.reply) },
      ];
      if (event.preview) output.push(await imageContent(event.preview));
      this.input.push({
        type: "function_call_output",
        call_id: event.callId,
        output,
      });
    } else {
      throw new Error("Unsupported model event");
    }
    const requestSignal = signal
      ? AbortSignal.any([signal, AbortSignal.timeout(120_000)])
      : AbortSignal.timeout(120_000);
    const response = await this.fetch("https://api.openai.com/v1/responses", {
      method: "POST",
      signal: requestSignal,
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${this.apiKey}`,
      },
      body: JSON.stringify({
        model: this.model,
        instructions: this.instructions,
        input: this.input,
        tools: this.tools,
        tool_choice: "required",
        parallel_tool_calls: false,
        store: false,
        include: ["reasoning.encrypted_content"],
        max_output_tokens: 4096,
      }),
    });
    const body = await response.json();
    if (!response.ok)
      throw new Error(
        `OpenAI request failed (${response.status}): ${body.error?.message ?? "request rejected"}`,
      );
    if (body.status !== "completed" || !Array.isArray(body.output)) {
      throw new Error(
        `OpenAI response was ${body.status ?? "invalid"}; no final edit will be saved`,
      );
    }
    // Preserve reasoning/tool items for continuation, but do not log private or
    // encrypted provider items or duplicate base64 images in the run transcript.
    this.input.push(...body.output);
    return {
      calls: body.output
        .filter((item) => item.type === "function_call")
        .map((item) => ({
          id: item.call_id,
          name: item.name,
          arguments: item.arguments,
        })),
      text: body.output
        .filter((item) => item.type === "message")
        .flatMap((item) => item.content ?? [])
        .filter((item) => item.type === "output_text")
        .map((item) => item.text)
        .join("\n"),
      usage: body.usage ?? null,
    };
  }
}
