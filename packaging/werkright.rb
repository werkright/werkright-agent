class Werkright < Formula
  desc "Connects your own AI assistant to werkright, a CLI and MCP server"
  homepage "https://werkright.com"
  version "{{VERSION}}"
  license "AGPL-3.0-only"

  base = "https://github.com/werkright/werkright-agent/releases/download/v{{VERSION}}"

  on_macos do
    on_arm do
      url "#{base}/werkright-macos-arm64.tar.gz"
      sha256 "{{macos-arm64.tar.gz}}"
    end
    on_intel do
      url "#{base}/werkright-macos-x64.tar.gz"
      sha256 "{{macos-x64.tar.gz}}"
    end
  end

  on_linux do
    on_arm do
      url "#{base}/werkright-linux-arm64.tar.gz"
      sha256 "{{linux-arm64.tar.gz}}"
    end
    on_intel do
      url "#{base}/werkright-linux-x64.tar.gz"
      sha256 "{{linux-x64.tar.gz}}"
    end
  end

  def install
    bin.install "werkright"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/werkright --version")
  end
end
