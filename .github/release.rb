# Run from the repository root with Apple or LLVM lipo and otool.
# Both jobs inspect the archives; the tap also checks the published manifest.
require "digest"
require "erb"
require "open3"
require "tmpdir"

def capture(*args)
  data, status = Open3.capture2(*args, binmode: true)
  abort "#{args.first} failed" unless status.success?
  data
end

def inspect_archive(path, arch)
  entries = capture("tar", "-tzf", path).lines.map(&:chomp)
  abort "Unexpected files: #{path}" unless entries.sort == %w[LICENSE necroproc]
  abort "Wrong license" unless capture("tar", "-xOzf", path, "LICENSE") == File.binread("LICENSE")

  Dir.mktmpdir do |dir|
    bin = File.join(dir, "necroproc")
    bytes = capture("tar", "-xOzf", path, "necroproc")
    abort "Cellar path in #{path}" if bytes.include?("/Cellar/")
    File.binwrite(bin, bytes)
    abort "Wrong architecture: #{path}" unless capture("lipo", "-archs", bin).strip == arch
    libs = capture("otool", "-L", bin).lines.drop(1).map(&:strip)
    unless libs.any? && libs.all? { |lib| lib.start_with?("/usr/lib/", "/System/Library/") }
      abort "Unexpected linkage: #{libs}"
    end
    commands = capture("otool", "-l", bin)
    floor = commands[/^\s*minos ([\d.]+)/, 1] ||
            commands[/cmd LC_VERSION_MIN_MACOSX\s+cmdsize \d+\s+version ([\d.]+)/, 1]
    abort "Missing macOS deployment target: #{path}" unless floor
    warn "#{path}: #{arch}, macOS #{floor}, system libraries only"
    Gem::Version.new(floor)
  end
end

command, destination = ARGV
manifest = File.read("Cargo.toml")
version = manifest[/^version = "((?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2})"$/, 1] or abort "Expected crate version X.Y.Z"
tag = version.delete_suffix(".0")
if %w[push release].include?(ENV["GITHUB_EVENT_NAME"])
  abort "Expected tag #{tag}" unless ENV["GITHUB_REF"] == "refs/tags/#{tag}"
end

case command
when "tag"
  puts tag
  exit
when "notes"
  sections = File.read("CHANGELOG.md").split(/(?=^## )/)
  notes = sections.select { |s| s.match?(/\A## #{Regexp.escape(version)} — \d{4}-\d{2}-\d{2}$/) }
  abort "Expected one changelog section for #{version}" unless notes.one? && !notes.first.lines.drop(1).join.strip.empty?
  print notes.first
  exit
when "package", "formula"
  # Continue with both archives.
else
  abort "Expected tag, notes, package or formula"
end

assets = {}
floors = { "aarch64" => "arm64", "x86_64" => "x86_64" }.map do |target, arch|
  name = "necroproc-#{tag}-#{target}-apple-darwin.tar.gz"
  path = File.join("dist", name)
  assets[arch] = [name, Digest::SHA256.file(path).hexdigest]
  inspect_archive(path, arch)
end
# One requirement covers both families. Refuse to round a newer floor down.
systems = { 11 => "big_sur", 12 => "monterey", 13 => "ventura", 14 => "sonoma",
            15 => "sequoia", 26 => "tahoe" }
floor = floors.max
system = systems.fetch(floor.segments.first)
abort "Check macOS requirement: #{floor}" unless floor == Gem::Version.new(floor.segments.first.to_s)

sums = assets.values.map { |name, sha| "#{sha}  #{name}\n" }.join
if command == "package"
  File.write("dist/SHA256SUMS", sums)
  exit
end
abort "Published checksums differ" unless sums == File.read("dist/SHA256SUMS")

description = manifest[/^description = "(.+)"$/, 1].delete_suffix(".")
if File.exist?(destination)
  current = File.read(destination)[%r{/releases/download/(\d+\.\d+(?:\.\d+)?)/}, 1] or abort "Unknown tap version"
  abort "Refusing to downgrade #{current}" if Gem::Version.new(current) > Gem::Version.new(version)
end
template = File.read(File.join(__dir__, "necroproc.rb.erb"))
File.write(destination, ERB.new(template, trim_mode: "-").result(binding))
