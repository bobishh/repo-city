defmodule RepoCity.GitHub.Inventory do
  @moduledoc false

  @budget_ms 16_000
  @limit 32 * 1024 * 1024
  @environment [
    {"GIT_TERMINAL_PROMPT", "0"},
    {"GIT_CONFIG_GLOBAL", "/dev/null"},
    {"GIT_CONFIG_NOSYSTEM", "1"},
    {"GIT_ASKPASS", "/bin/false"},
    {"GIT_NO_LAZY_FETCH", "1"}
  ]

  def fetch(owner, repository, head, base) do
    with git when is_binary(git) <- System.find_executable("git"),
         timeout when is_binary(timeout) <-
           System.find_executable("timeout") || System.find_executable("gtimeout") do
      directory =
        Path.join(
          System.tmp_dir!(),
          "repo-city-tree-" <> Base.url_encode64(:crypto.strong_rand_bytes(16), padding: false)
        )

      case File.mkdir(directory) do
        :ok ->
          try do
            fetch_trees(git, timeout, directory, owner, repository, head, base)
          after
            File.rm_rf(directory)
          end

        {:error, _} ->
          {:error, 503}
      end
    else
      _ -> {:error, 503}
    end
  end

  defp fetch_trees(git, timeout, directory, owner, repository, head, base) do
    deadline = System.monotonic_time(:millisecond) + @budget_ms
    run = &run(git, timeout, directory, deadline, &1)
    remote = "https://github.com/#{owner}/#{repository}.git"
    revisions = [head, base] |> Enum.reject(&is_nil/1) |> Enum.uniq()

    fetch = [
      "-c",
      "protocol.version=2",
      "fetch",
      "--quiet",
      "--no-tags",
      "--no-auto-maintenance",
      "--filter=blob:none",
      "--depth=1",
      remote | revisions
    ]

    with {"", 0} <- run.(["init", "--quiet", "--bare"]),
         {"", 0} <- run.(fetch),
         {:ok, after_files} <- tree(run, head),
         {:ok, before_files} <-
           if(is_nil(base), do: {:ok, []}, else: tree(run, base)),
         {:ok, body} <- Jason.encode(inventory(head, base, after_files, before_files)),
         true <- byte_size(body) <= @limit do
      {:ok, "GIT", body, nil}
    else
      {:error, status} -> {:error, status}
      false -> {:error, 413}
      {_, status} when status in [124, 137] -> {:error, 504}
      _ -> {:error, 404}
    end
  end

  defp inventory(head, base, current, previous) do
    before = Map.new(previous, fn [path, oid, mode] -> {path, {oid, mode}} end)
    after_ids = Map.new(current, fn [path, oid, mode] -> {path, {oid, mode}} end)

    %{
      head: head,
      base: base,
      after: current,
      before_changes:
        Enum.reject(previous, fn [path, oid, mode] -> after_ids[path] == {oid, mode} end),
      absent_from_base:
        if(base, do: Enum.reject(Map.keys(after_ids), &Map.has_key?(before, &1)), else: [])
    }
  end

  defp tree(run, revision) do
    case run.(["ls-tree", "-r", "-z", revision]) do
      {body, 0} when byte_size(body) <= @limit ->
        try do
          files =
            body
            |> :binary.split(<<0>>, [:global])
            |> Enum.flat_map(fn line ->
              case :binary.split(line, "\t") do
                [<<mode::binary-size(6), " blob ", oid::binary>>, path] -> [[path, oid, mode]]
                _ -> []
              end
            end)

          {:ok, files}
        rescue
          ArgumentError -> {:error, 502}
        end

      {_, 0} ->
        {:error, 413}

      {_, status} when status in [124, 137] ->
        {:error, 504}

      _ ->
        {:error, 502}
    end
  end

  defp run(git, timeout, directory, deadline, args) do
    remaining = deadline - System.monotonic_time(:millisecond)

    if remaining <= 0 do
      {"", 124}
    else
      duration = :erlang.float_to_binary(remaining / 1000, decimals: 3) <> "s"

      System.cmd(timeout, ["--kill-after=1s", duration, git | args],
        cd: directory,
        env: @environment,
        stderr_to_stdout: true
      )
    end
  end
end
