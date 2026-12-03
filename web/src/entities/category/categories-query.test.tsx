import type { QueryClient } from "@tanstack/react-query";
import { act, waitFor } from "@testing-library/react";
import { toast } from "sonner";
import { describe, expect, it, vi } from "vitest";

import { renderHookWithQuery } from "@/test/render";
import {
  ALUGUEL,
  CATEGORIES,
  COMBUSTIVEL,
  COMIDA,
  LUZ,
  MERCADO,
  PARCELA,
  problem,
  stubApi,
  VEICULO,
  WITH_MIXED_GROUP,
} from "@/test/stub-api";

import {
  categoriesQuery,
  kindsOf,
  ofKind,
  useArchiveCategory,
  useCategories,
  useUpdateCategory,
} from "./categories-query";

const loaded = async () => {
  const hook = renderHookWithQuery(() => ({
    list: useCategories("daily"),
    update: useUpdateCategory(),
    archive: useArchiveCategory(),
  }));
  await waitFor(() => expect(hook.result.current.list.data).toBeDefined());
  return hook;
};

const nameOf = (client: QueryClient, id: string) =>
  client.getQueryData(categoriesQuery.queryKey)?.find((each) => each.id === id)?.name;

const gets = (requests: Request[]) => requests.filter((request) => request.method === "GET").length;

describe("useCategories", () => {
  it("keeps only the categories of the asked kind", async () => {
    stubApi({ "GET /api/categories": { status: 200, body: CATEGORIES } });
    const { result } = renderHookWithQuery(() => useCategories("bill"));

    await waitFor(() => expect(result.current.data).toEqual([ALUGUEL, LUZ]));
  });

  it("adds the parent of another kind that holds one of the kind's categories", async () => {
    stubApi({ "GET /api/categories": { status: 200, body: WITH_MIXED_GROUP } });
    const { result } = renderHookWithQuery(() => useCategories("daily"));

    await waitFor(() => expect(result.current.data).toEqual([COMIDA, MERCADO, VEICULO, COMBUSTIVEL]));
  });
});

describe("ofKind", () => {
  const CASA = { ...ALUGUEL, id: "c1000000-0000-4000-8000-000000000030", name: "Casa" };

  it("keeps the kind's categories and the parents of another kind that hold them", () => {
    expect(ofKind([VEICULO, COMBUSTIVEL, PARCELA, CASA], "daily").map((each) => each.name)).toEqual([
      "Veículo",
      "Combustível",
    ]);
  });

  it("lists every kind a group shows in", () => {
    expect(kindsOf(VEICULO, [VEICULO, COMBUSTIVEL, PARCELA]).sort()).toEqual(["bill", "daily"]);
    expect(kindsOf(MERCADO, CATEGORIES)).toEqual(["daily"]);
  });
});

describe("useUpdateCategory", () => {
  it("shows the change before the server answers, sends it and refetches the list", async () => {
    const renamed = { ...MERCADO, name: "Supermercado", icon: "store" };
    const requests = stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`PATCH /api/categories/${MERCADO.id}`]: { status: 200, body: renamed },
    });
    const { result, client } = await loaded();
    const answered = vi.fn();
    const stubbed = globalThis.fetch;
    let answer: () => void = () => undefined;
    vi.stubGlobal("fetch", async (request: Request) => {
      if (request.method === "PATCH")
        await new Promise<void>((resolve) => {
          answer = resolve;
        });
      answered(request.method);
      return stubbed(request);
    });

    act(() => result.current.update.mutate({ id: MERCADO.id, name: "Supermercado", icon: "store" }));

    await waitFor(() => expect(nameOf(client, MERCADO.id)).toBe("Supermercado"));
    expect(answered).not.toHaveBeenCalledWith("PATCH");
    act(() => answer());
    await waitFor(() => expect(result.current.update.isSuccess).toBe(true));
    const patch = requests.find((request) => request.method === "PATCH");
    expect(await patch?.json()).toEqual({ name: "Supermercado", icon: "store" });
    await waitFor(() => expect(gets(requests)).toBe(2));
  });

  it("puts the list back when the server refuses", async () => {
    stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`PATCH /api/categories/${MERCADO.id}`]: { status: 409, body: problem(409, "already-exists") },
    });
    const { result, client } = await loaded();

    act(() => result.current.update.mutate({ id: MERCADO.id, name: "Comida fora" }));

    await waitFor(() => expect(result.current.update.isError).toBe(true));
    expect(client.getQueryData(categoriesQuery.queryKey)?.find((each) => each.id === MERCADO.id)?.name).toBe("Mercado");
  });
});

describe("useArchiveCategory", () => {
  it("archives by id and refetches the list", async () => {
    const requests = stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`DELETE /api/categories/${MERCADO.id}`]: { status: 204 },
    });
    const { result } = await loaded();

    act(() => result.current.archive.mutate(MERCADO.id));

    await waitFor(() => expect(result.current.archive.isSuccess).toBe(true));
    expect(requests.filter((request) => request.method === "DELETE")).toHaveLength(1);
    await waitFor(() => expect(gets(requests)).toBe(2));
  });

  it("refreshes the cofrinhos, which are the subcategories of Economia", async () => {
    stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`DELETE /api/categories/${MERCADO.id}`]: { status: 204 },
      [`PATCH /api/categories/${MERCADO.id}`]: { status: 200, body: MERCADO },
    });
    const { result, client } = await loaded();
    client.setQueryData(["cofrinhos"], {});

    await act(() => result.current.archive.mutateAsync(MERCADO.id));
    expect(client.getQueryState(["cofrinhos"])?.isInvalidated).toBe(true);
    client.setQueryData(["cofrinhos"], {});
    await act(() => result.current.update.mutateAsync({ id: MERCADO.id, target: "100.00" }));
    expect(client.getQueryState(["cofrinhos"])?.isInvalidated).toBe(true);
  });

  it("sends the DELETE with keepalive so it survives the page closing", async () => {
    const requests = stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`DELETE /api/categories/${MERCADO.id}`]: { status: 204 },
    });
    const { result } = await loaded();

    await act(() => result.current.archive.mutateAsync(MERCADO.id));

    expect(requests.find((request) => request.method === "DELETE")?.keepalive).toBe(true);
  });

  it("refreshes the months, entries and reports the erased movements showed in, only on success", async () => {
    stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`DELETE /api/categories/${MERCADO.id}`]: { status: 204 },
      [`DELETE /api/categories/${LUZ.id}`]: { status: 500, body: problem(500, "Falhou.") },
    });
    const { result, client } = await loaded();
    const keys = ["month", "transactions", "report"];
    const invalidated = () => keys.map((key) => client.getQueryState([key])?.isInvalidated);
    const seed = () => {
      for (const key of keys) client.setQueryData([key], {});
    };

    seed();
    await act(() => result.current.archive.mutateAsync(LUZ.id).catch(() => undefined));
    expect(invalidated()).toEqual([false, false, false]);
    await act(() => result.current.archive.mutateAsync(MERCADO.id));
    expect(invalidated()).toEqual([true, true, true]);
  });

  it("toasts a refusal from its own options, so it shows even with no caller left", async () => {
    const error = vi.spyOn(toast, "error");
    stubApi({
      "GET /api/categories": { status: 200, body: CATEGORIES },
      [`DELETE /api/categories/${MERCADO.id}`]: {
        status: 422,
        body: { ...problem(422, "Server words."), type: "urn:soldi:error:cofrinho-has-bill" },
      },
      [`DELETE /api/categories/${LUZ.id}`]: {
        status: 422,
        body: { ...problem(422, "Server words."), type: "urn:soldi:error:cofrinho-not-empty" },
      },
      [`DELETE /api/categories/${ALUGUEL.id}`]: { status: 500, body: problem(500, "Server words.") },
    });
    const { result } = renderHookWithQuery(() => ({
      plain: useArchiveCategory(),
      cofrinho: useArchiveCategory({ notEmpty: "Resgate tudo antes de excluir", failed: "Falhou o cofrinho." }),
    }));

    for (const id of [MERCADO.id, LUZ.id, ALUGUEL.id])
      await act(() => result.current.plain.mutateAsync(id).catch(() => undefined));
    await act(() => result.current.cofrinho.mutateAsync(ALUGUEL.id).catch(() => undefined));

    expect(error.mock.calls.map(([message]) => message)).toEqual([
      "Exclua a conta fixa que guarda neste cofrinho antes de excluí-lo.",
      "Resgate tudo antes de excluir.",
      "Não foi possível excluir a categoria.",
      "Falhou o cofrinho.",
    ]);
    error.mockRestore();
  });
});
