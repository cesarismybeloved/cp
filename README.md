# ♡ cp — Just Monika

**Um comando familiar. Um terminal mais bonito. E, de preferência, menos arquivos perdidos.**

`cp` é uma implementação em Rust inspirada no clássico comando `cp` do GNU Coreutils. Ele reúne opções conhecidas de cópia, algumas funcionalidades extras e uma identidade visual para o terminal inspirada em *Doki Doki Literature Club*.

Sim, é um utilitário de cópia de arquivos. Não vai escrever sua aplicação do clube de literatura, confessar seus sentimentos ou consertar suas decisões de vida.

...Mas posso pelo menos cuidar dos seus arquivos. ♡

Desenvolvido para Linux e sistemas UNIX-like, sem dependências extras em tempo de execução.

> [!NOTE]
> **Estado do projeto**
>
> As alterações mais recentes do código ainda não foram verificadas com uma compilação e execução de testes limpas. O tratamento de reflinks, arquivos especiais, ciclos de links simbólicos, `umask` e limpeza de cópias parciais ainda precisa de validação.
>
> Antes de confiar nesta versão com arquivos importantes, execute `cargo build --release`, `cargo test` e `cargo clippy --all-targets`.
>
> Eu sei que você confia em mim. Mas faça backup mesmo assim. ♡

## Requisitos

- Rust 1.79 ou superior.
- Linux ou sistema UNIX-like compatível com as APIs de `std::os::unix`.

## Compilação e testes

```sh
cargo build --release
cargo test
cargo clippy --all-targets
```

O executável de release ficará em `target/release/cp`.

Quer ajudar no projeto? Começar executando os testes já é ótimo. E, ao contrário das reuniões do clube de literatura, ninguém vai pedir para você ler poesia em voz alta.

## Alguns exemplos

```sh
cp file.txt copy.txt
cp -r folder/ destination/
cp -a source/ backup/           # preserva links, metadados e hard links
cp -p file.txt another.txt     # preserva permissões, proprietário, timestamps e ACLs
cp -n source destination       # nunca sobrescreve um arquivo existente
cp -u source destination       # copia apenas se a origem for mais recente
cp -l source destination      # cria um hard link
cp -s source destination      # cria um link simbólico com destino absoluto
cp --reflink=auto disk.img copy.img
cp -V large.iso /mnt/usb/      # verifica a cópia usando SHA-256
cp --stats -r src/ dst/        # imprime um relatório em stderr
```

Comandos familiares, alguns truques extras. Nada muito dramático: estamos copiando arquivos, não quebrando a quarta parede.

## Opções

As opções implementadas incluem:

- **Cópia:** `-r`, `-R`, `-a`, `-f`, `-i`, `-n`, `-u`, `-v`, `-q`
- **Metadados:** `-p`, `--preserve=LIST`
- **Links:** `-d`, `-l`, `-s`, `-P`, `-L`, `-H`
- **Destino:** `-t DIR`, `-T`, `--remove-destination`, `--parents`
- **Sistema de arquivos:** `-x`
- **Estratégias de cópia:** `--reflink[=auto|always|never]`
- **Progresso e relatórios:** `--progress`, `--no-progress`, `--report`, `--stats`
- **Identidade visual:** `--no-color`, `--banner`, `--github`
- **Opções padrão:** `--help`, `--version`

Execute `cp --help` para consultar a lista completa.

E sim, a ajuda tem cores. Um terminal também merece um pouco de carinho.

## Como os arquivos são copiados

O processo de cópia é intencionalmente simples:

1. **FICLONE** é tentado quando a política de reflink permite. Isso solicita ao sistema de arquivos um clone copy-on-write por meio de `ioctl`.
2. Se o clone não estiver disponível e a política for `auto`, o programa recorre a `std::fs::copy`. No Linux, o Rust pode utilizar mecanismos do kernel como `copy_file_range` ou `sendfile`, com fallback para leitura e escrita quando necessário.

Com `--reflink=auto`, uma falha indicando que o clone não é suportado é lembrada. Assim, o programa não fica repetindo uma solicitação que o sistema de arquivos já recusou.

Não existe uma camada própria de syscalls de cópia nem um mecanismo de cópia paralela. Como não foi demonstrado que isso melhora o caminho padrão, não foi adicionado só para enfeitar o README.

Eu sei, autocontrole. Impressionante, não é?

## Links simbólicos

O comportamento padrão depende de a cópia ser recursiva:

- Sem `-r`, os caminhos de origem informados na linha de comando são seguidos.
- Com `-r`, links simbólicos encontrados dentro da árvore são copiados como links (`-P`), a menos que `-L` seja selecionado.
- `-H` segue apenas links simbólicos informados diretamente na linha de comando.
- `-a` e `-d` implicam `-P`.
- Com `-L`, um link que aponta para um ancestral é detectado e reportado como ciclo.

Links simbólicos são atalhos adoráveis. Também são excelentes em fazer você andar em círculos.

Esta implementação tenta não seguir um deles até o fim dos tempos. ♡

## Metadados e atributos

- `-p` preserva permissões, proprietário, timestamps e ACLs POSIX.
- `-a` e `--preserve=xattr` copiam atributos estendidos, incluindo ACLs POSIX.
- As ACLs são aplicadas depois do modo do arquivo, pois alterar as permissões pode reescrever a máscara da ACL.
- Entradas de ACL recusadas pelo sistema de arquivos com `EINVAL` são ignoradas. Atributos estendidos não suportados e namespaces nos quais o processo não pode escrever também são ignorados.

A preservação do proprietário é feita conforme as permissões disponíveis: um processo sem privilégios não pode atribuir arquivos a qualquer proprietário.

Eu adoraria resolver isso com uma mensagem bonitinha no terminal, mas o sistema operacional ainda diria não.

## Quando algo dá errado

Se uma cópia falhar depois de criar um novo destino, o arquivo parcial é removido. Um destino que já existia antes da operação é mantido.

Ao receber `SIGINT`, `SIGTERM` ou `SIGHUP`, o programa tenta desfazer os caminhos criados durante a execução atual. Arquivos, links e diretórios são removidos na ordem inversa de criação. Caminhos que já existiam antes da execução nunca são adicionados ao registro de rollback.

O registro possui capacidade fixa de 4 MiB. Se ficar cheio, o programa informa que o rollback pode ser incompleto.

Além disso, se um destino existente já tiver sido sobrescrito, uma interrupção pode deixá-lo truncado: o conteúdo antigo não pode ser reconstruído.

Eu consigo limpar a bagunça de uma cópia que falhou. Não consigo voltar no tempo. Até a Monika tem limites.

## Diferenças conhecidas em relação ao GNU `cp`

- **Sockets:** a cópia de sockets não é suportada e resulta em erro.
- **FIFOs e nós de dispositivos:** são recriados com `mknod`, inclusive sem `-r`. Em alguns casos não recursivos, o GNU `cp` leria de uma FIFO ou dispositivo; esta implementação evita esse comportamento. Criar nós de dispositivos exige as permissões adequadas.
- **Timestamps de arquivos especiais:** `-p` preserva timestamps de FIFOs e links simbólicos sem abrir o destino do link.
- **Sobrescritas interrompidas:** um destino que já existia e foi sobrescrito pode permanecer truncado se a operação for interrompida.
- **Precedência de opções:** `-f` cancela `-i`. Quando `-i` e `-n` são informados juntos, a última opção prevalece.

Compatibilidade é um processo, não um feitiço. Não presuma que todos os casos extremos se comportam exatamente como no GNU `cp`.

## Progresso e saída do terminal

O terminal ganha algumas cores. Os scripts continuam recebendo uma saída limpa. Todo mundo feliz — que conceito!

- A barra de progresso é escrita em `stderr` e atualizada após cada arquivo concluído. Ela não é atualizada durante a cópia de um único arquivo grande.
- O progresso é automático quando `stderr` é um terminal. Ele é desativado por `-q`, `-v`, `-i` ou `--no-progress`, e pode ser ativado explicitamente com `--progress`.
- O relatório `[OK]` aparece quando a saída é um terminal. Use `--report` para solicitá-lo também quando a saída estiver redirecionada.
- `-q` suprime o relatório, a saída detalhada e as estatísticas.
- `--no-color` desativa a estilização. A variável de ambiente padrão `NO_COLOR` também é respeitada.
- `--banner` imprime o banner inicial e encerra o programa quando nenhum caminho é informado.
- `--github` exibe o cartão centralizado do projeto, com links e créditos.

Para pipelines e scripts, `-q` costuma ser a opção mais silenciosa. Sim, ela se chama literalmente `quiet`. Eu aprecio nomes bem escolhidos.

## Testes de desempenho

O script `bench/compare.sh` compara esta implementação com o GNU `cp` em três cenários:

- Muitos arquivos pequenos.
- Um arquivo grande.
- Uma árvore de diretórios profundamente aninhada.

O script alterna qual implementação executa primeiro, verifica a saída fora do trecho cronometrado e informa os tempos mediano, mínimo e máximo.

**O benchmark ainda não foi executado nesta versão, então não há resultados para divulgar.** Execute-o na máquina que você pretende usar: o armazenamento e o sistema de arquivos podem mudar bastante o resultado.

```sh
cargo build --release
bench/compare.sh
```

Argumentos opcionais:

```sh
bench/compare.sh [runs=20] [large_MiB=1024] [small_files=20000] [deep_levels=200]
```

Defina `SYNC=1` para limpar os caches antes de cada execução cronometrada. Isso pode deixar o benchmark consideravelmente mais lento, especialmente no armazenamento do Android.

Por favor, não coloque "o `cp` mais rápido do mundo" no README antes de medir. Eu tenho padrões. Padrões muito fofos, mas ainda são padrões.

## Notas sobre Termux e Android

Alguns sistemas de arquivos do Android rejeitam `link(2)` com `EPERM`. Nesse caso, os testes de hard links são ignorados e uma mensagem é exibida.

Para executá-los, defina `TMPDIR` para um sistema de arquivos que ofereça suporte a hard links.

O Android tem suas particularidades com sistemas de arquivos. Vamos chamar isso de personalidade.

## Estrutura do projeto

```text
src/main.rs       ponto de entrada e tratamento dos argumentos
src/cli.rs        análise das opções da linha de comando
src/copy.rs       mecanismo de cópia, recursão, sobrescrita e limpeza
src/strategy.rs   FICLONE, fallback de cópia, FIFOs e tratamento de umask
src/metadata.rs   proprietário, permissões, timestamps, ACLs e xattrs
src/sha256.rs     implementação SHA-256 usada por -V
src/colors.rs     paleta inspirada em DDLC e detecção do terminal
src/errors.rs     formatação de erros no estilo GNU
src/stats.rs      estatísticas de cópia
src/progress.rs   barra de progresso do terminal
src/interrupt.rs  rollback após interrupções
src/ui.rs         estilização da ajuda e apresentação no terminal
tests/cli.rs      testes de integração de ponta a ponta
bench/compare.sh  comparação reproduzível com GNU cp
poems/            o pequeno poema incluído com --ddlc
```

Um pequeno mapa para você saber onde cada coisa mora. Não precisa se perder no código; eu perceberia.

## Instalação

O Makefile oferece alguns atalhos:

```sh
make              # formata e compila o binário de release
make test         # executa os testes
make clippy       # executa o Clippy
make check        # testes + Clippy
make install      # instala em $(PREFIX)/bin/cp
make uninstall    # remove o binário instalado
make clean        # remove os arquivos de compilação
```

Por padrão, a instalação usa `/usr/local` como prefixo. O `PREFIX` do próprio Termux é respeitado. Você pode alterar o destino usando `PREFIX=/algum/caminho`.

> [!WARNING]
> **Instalar este binário como `cp` pode substituir ou ocultar o comando `cp` do sistema.**
>
> Confira o destino antes de executar `make install`. Seu sistema operacional já tem um comando de cópia perfeitamente funcional. Não vamos começar uma briga de família.

## Um pequeno recado

Obrigada por dar a este pequeno comando um lugar no seu terminal.

Espero que ele torne a movimentação de arquivos um pouquinho mais agradável. E, se algo der errado, bom... vamos ler a mensagem de erro juntos. É para isso que o terminal existe.

Afinal, até os arquivos merecem um pouco de atenção.

**Just Monika. ♡**

---

# ♡ cp — Just Monika

**A familiar command. A prettier terminal. And, hopefully, fewer lost files.**

`cp` is a Rust implementation inspired by the classic GNU Coreutils `cp` command. It brings familiar copying options, a few extra conveniences, and a terminal identity inspired by *Doki Doki Literature Club*.

Yes, it's a file-copying utility. It won't write your literature club application, confess your feelings, or fix your life choices.

...But I can at least take care of your files. ♡

Designed for Linux and UNIX-like systems, with no extra runtime dependencies.

> [!NOTE]
> **Project status**
>
> The latest source changes have not yet been verified by a fresh build and test run. Reflink handling, special files, symlink-cycle detection, `umask` handling, and partial-copy cleanup still need validation.
>
> Before relying on this version with important files, run `cargo build --release`, `cargo test`, and `cargo clippy --all-targets`.
>
> I know you trust me. But make a backup anyway. ♡

## Requirements

- Rust 1.79 or newer.
- Linux or a UNIX-like system supported by `std::os::unix`.

## Build and test

```sh
cargo build --release
cargo test
cargo clippy --all-targets
```

The release binary will be at `target/release/cp`.

Want to help with the project? Running the tests is a lovely start. And unlike my literature club meetings, they won't ask you to read poetry aloud.

## A few examples

```sh
cp file.txt copy.txt
cp -r folder/ destination/
cp -a source/ backup/           # preserve links, metadata, and hard links
cp -p file.txt another.txt     # preserve mode, owner, timestamps, and ACLs
cp -n source destination       # never overwrite an existing file
cp -u source destination       # copy only when the source is newer
cp -l source destination      # create a hard link
cp -s source destination      # create a symbolic link with an absolute target
cp --reflink=auto disk.img copy.img
cp -V large.iso /mnt/usb/      # verify the copy using SHA-256
cp --stats -r src/ dst/        # print a report to stderr
```

Familiar commands, a few extra tricks. Nothing too dramatic — we're copying files, not breaking the fourth wall.

## Options

Implemented options include:

- **Copying:** `-r`, `-R`, `-a`, `-f`, `-i`, `-n`, `-u`, `-v`, `-q`
- **Metadata:** `-p`, `--preserve=LIST`
- **Links:** `-d`, `-l`, `-s`, `-P`, `-L`, `-H`
- **Destination handling:** `-t DIR`, `-T`, `--remove-destination`, `--parents`
- **Filesystem handling:** `-x`
- **Copy strategies:** `--reflink[=auto|always|never]`
- **Progress and reports:** `--progress`, `--no-progress`, `--report`, `--stats`
- **Terminal identity:** `--no-color`, `--banner`, `--github`
- **Standard options:** `--help`, `--version`

Run `cp --help` for the complete list.

And yes, the help screen has colors. A terminal deserves a little affection, too.

## How files are copied

The copy path is deliberately straightforward:

1. **FICLONE** is attempted when the reflink policy allows it. This requests a copy-on-write clone from the filesystem through `ioctl`.
2. If cloning is unavailable and the policy is `auto`, the program falls back to `std::fs::copy`. On Linux, Rust may use kernel facilities such as `copy_file_range` or `sendfile`, with a read/write fallback when needed.

With `--reflink=auto`, a failure indicating that cloning is unsupported is remembered. This prevents the program from repeatedly requesting something the filesystem has already refused.

There is no custom copy-syscall layer or parallel copy engine. Neither has been shown to improve the default path here, so neither was added just to decorate the README.

I know. Restraint. Impressive, isn't it?

## Symbolic links

The default behavior depends on whether the copy is recursive:

- Without `-r`, source paths supplied on the command line are followed.
- With `-r`, symbolic links found inside the tree are copied as links (`-P`), unless `-L` is selected.
- `-H` follows only symbolic links supplied directly on the command line.
- `-a` and `-d` imply `-P`.
- With `-L`, a link pointing to an ancestor is detected and reported as a cycle.

Symbolic links are adorable little shortcuts. They're also very good at sending you in circles.

This implementation tries not to follow one forever. ♡

## Metadata and attributes

- `-p` preserves mode, ownership, timestamps, and POSIX ACLs.
- `-a` and `--preserve=xattr` copy extended attributes, including POSIX ACLs.
- ACLs are applied after the file mode because changing the mode can rewrite the ACL mask.
- ACL entries rejected by the filesystem with `EINVAL` are skipped. Unsupported xattrs and namespaces the process cannot write are also skipped.

Ownership preservation is best-effort: an unprivileged process cannot assign files to arbitrary owners.

I'd love to solve that with a cute terminal message, but the operating system would still say no.

## When something goes wrong

If a copy fails after creating a new destination, the partial file is removed. A destination that existed before the operation is left alone.

On `SIGINT`, `SIGTERM`, or `SIGHUP`, the program attempts to roll back paths created during the current run. It removes files, links, and directories in reverse creation order. Paths that existed before the run are never added to the rollback journal.

The journal has a fixed capacity of 4 MiB. If it fills up, the program reports that rollback may be incomplete.

Also, if an existing destination was already overwritten, an interruption can leave it truncated — the old contents cannot be reconstructed.

I can clean up after a failed copy. I cannot turn back time. Even Monika has limits.

## Known differences from GNU `cp`

- **Sockets:** copying sockets is not supported and results in an error.
- **FIFOs and device nodes:** these are recreated with `mknod`, including without `-r`. GNU `cp` would read from a FIFO or device in some non-recursive cases; this implementation avoids that behavior. Creating device nodes requires the appropriate privileges.
- **Special-file timestamps:** `-p` preserves timestamps on FIFOs and symbolic links without opening the target.
- **Interrupted overwrites:** a destination that already existed and was overwritten may remain truncated if the operation is interrupted.
- **Option precedence:** `-f` cancels `-i`. When `-i` and `-n` are both supplied, the last one wins.

Compatibility is a process, not a magic spell. Please don't assume every edge case behaves exactly like GNU `cp`.

## Progress and terminal output

The terminal gets a little color. Scripts get clean output. Everyone wins.

- The progress bar is written to `stderr` and updates after each completed file. It does not update in the middle of a single large-file copy.
- Progress is automatic when `stderr` is a terminal. It is disabled by `-q`, `-v`, `-i`, or `--no-progress`, and can be explicitly enabled with `--progress`.
- The `[OK]` report is shown when output is a terminal. Use `--report` to request it when output is redirected, too.
- `-q` suppresses the report, verbose output, and statistics.
- `--no-color` disables styling. The standard `NO_COLOR` environment variable is respected as well.
- `--banner` prints the startup banner and exits if no paths were supplied.
- `--github` displays the centered project card with its links and credits.

For pipelines and scripts, `-q` is usually the quietest choice. Yes, the option is literally called `quiet`. I appreciate a well-named variable.

## Benchmarks

`bench/compare.sh` compares this implementation with GNU `cp` across three workloads:

- Many small files.
- One large file.
- A deeply nested directory tree.

The script alternates which implementation runs first, verifies output outside the timed section, and reports median, minimum, and maximum times.

**The benchmark has not been run for this version, so there are no results to claim.** Run it on the machine you care about; storage and filesystem behavior can change the story quite a bit.

```sh
cargo build --release
bench/compare.sh
```

Optional arguments:

```sh
bench/compare.sh [runs=20] [large_MiB=1024] [small_files=20000] [deep_levels=200]
```

Set `SYNC=1` to flush caches before each timed run. Be warned: that can make the benchmark considerably slower, especially on Android storage.

Please don't put "fastest `cp` ever" in the README before measuring it. I have standards. Very cute standards, but standards.

## Termux and Android notes

Some Android filesystems reject `link(2)` with `EPERM`. In that case, hard-link tests are skipped with a message.

To run those tests, set `TMPDIR` to a filesystem that supports hard links.

Android is a little particular about filesystems. Let's call it personality.

## Project layout

```text
src/main.rs       entry point and operand handling
src/cli.rs        command-line option parsing
src/copy.rs       copy engine, recursion, overwrite handling, and cleanup
src/strategy.rs   FICLONE, copy fallback, FIFOs, and umask handling
src/metadata.rs   ownership, mode, timestamps, ACLs, and xattrs
src/sha256.rs     SHA-256 implementation used by -V
src/colors.rs     DDLC-inspired palette and terminal detection
src/errors.rs     GNU-style error formatting
src/stats.rs      copy statistics
src/progress.rs   terminal progress bar
src/interrupt.rs  rollback after interruption
src/ui.rs         help styling and terminal presentation
tests/cli.rs      end-to-end integration tests
bench/compare.sh  reproducible comparison with GNU cp
poems/            the little poem bundled with --ddlc
```

A small map of where everything lives. No need to get lost in the codebase — I would notice.

## Installation

The Makefile provides a few shortcuts:

```sh
make              # format and build the release binary
make test         # run tests
make clippy       # run Clippy
make check        # tests + Clippy
make install      # install to $(PREFIX)/bin/cp
make uninstall    # remove the installed binary
make clean        # remove build output
```

By default, installation uses `/usr/local` as the prefix. Termux's own `PREFIX` is respected. You can change the destination with `PREFIX=/some/path`.

> [!WARNING]
> **Installing this binary as `cp` can replace or shadow your system's `cp` command.**
>
> Check the destination before running `make install`. Your operating system already has a perfectly good copy command. Let's not start a family argument.

## A little note

Thank you for giving this little command a place in your terminal.

I hope it makes moving files a little nicer. And if something goes wrong, well... we'll read the error message together. That's what the terminal is for.

After all, even files deserve a little attention.

**Just Monika. ♡**
