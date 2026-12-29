# Source from run-release-sequence.sh. Keep network checks read-only in previews.

read_remote_target() {
  local remote="$1" branch="$2" dry_run="$3" line status
  local ref="refs/heads/$branch"
  if line="$(git ls-remote --exit-code "$remote" "$ref")"; then
    printf '%s\n' "${line%%$'\t'*}"
  else
    status=$?
    if [[ "$dry_run" == 1 && "$status" != 2 ]]; then
      echo "[dry-run] Remote unavailable. Using cached $remote/$branch for this preview." >&2
      git rev-parse --verify "refs/remotes/$remote/$branch^{commit}"
    else
      echo "Error: could not read $remote/$branch." >&2
      return 1
    fi
  fi
}

lock_release_target() {
  local remote="$1" branch="$2" expected="$3" dry_run="$4" remote_sha head
  head="$(git rev-parse --verify 'HEAD^{commit}')" || return 1
  if [[ "$dry_run" == 1 ]]; then
    remote_sha="$(read_remote_target "$remote" "$branch" "$dry_run")" || return 1
  else
    remote_sha="$(git rev-parse --verify "refs/remotes/$remote/$branch^{commit}")" || return 1
  fi
  if [[ "$head" != "$remote_sha" ]]; then
    echo "Error: HEAD $head does not match $remote/$branch ($remote_sha)." >&2
    return 1
  fi
  if [[ -n "$expected" && "$head" != "${expected,,}" ]]; then
    echo "Error: HEAD $head does not match --expected-sha $expected." >&2
    return 1
  fi
  printf '%s\n' "$head"
}

verify_release_target() {
  local remote="$1" branch="$2" locked="$3" dry_run="$4" remote_sha head current_branch
  current_branch="$(git symbolic-ref --quiet --short HEAD)" || return 1
  head="$(git rev-parse --verify 'HEAD^{commit}')" || return 1
  remote_sha="$(read_remote_target "$remote" "$branch" "$dry_run")" || return 1
  if [[ "$current_branch" != "$branch" || "$head" != "$locked" || "$remote_sha" != "$locked" ]]; then
    echo "Error: release target drifted from $locked (HEAD $head on $current_branch, $remote/$branch $remote_sha)." >&2
    return 1
  fi
}
