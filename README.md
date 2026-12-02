# ♡ cp — Just Monika

**Um comando familiar. Um terminal mais bonito. E menos arquivos perdidos, de preferência.**

`cp` é uma implementação em Rust inspirada no comando `cp` do GNU Coreutils. Ela reúne opções de cópia conhecidas, alguns recursos extras e uma identidade visual para o terminal inspirada em *Doki Doki Literature Club*.

É isso mesmo: um programa para copiar arquivos. Não escreve poemas por você, não resolve seus problemas amorosos e não vai perguntar por que aquela pasta chamada `backup-final-final-2` ainda existe.

Mas posso ajudar a manter seus arquivos no lugar. ♡

Desenvolvido para Linux e sistemas UNIX-like, sem dependências extras em tempo de execução.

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

Quer contribuir? Comece executando os testes e explorando o código. É uma maneira bem melhor de conhecer o projeto do que sair alterando tudo de uma vez — embora eu admita que a tentação seja grande.

## Alguns exemplos

```sh
cp file.txt copy.txt
cp -r folder/ destination/
cp -a source/ backup/           # preserva links, metadados e hard links
cp -p file.txt another.txt     # preserva permissões, proprietário, timestamps e ACLs
cp -n source destination       # nunca sobrescreve um arquivo existente
cp -u source destination       # copia apenas se a origem for mais recente
cp -l source destination       # cria um hard link
cp -s source destination       # cria um link simbólico com destino absoluto
cp --reflink=auto disk.img copy.img
cp -V large.iso /mnt/usb/      # verifica a cópia usando SHA-256
cp --stats -r src/ dst/        # imprime um relatório em stderr
```

As opções devem parecer familiares se você já usa o `cp` tradicional. Algumas têm companhia nova, mas a ideia continua sendo a mesma: copiar o que você pediu, sem transformar uma tarefa simples numa aventura.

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

E sim, a ajuda tem cores. Não são necessárias para copiar arquivos, eu sei. Ainda assim, deixam o terminal um pouco mais agradável.

## Como os arquivos são copiados

O caminho de cópia é direto:

1. **FICLONE** é tentado quando a política de reflink permite. Isso solicita ao sistema de arquivos um clone copy-on-write por meio de `ioctl`.
2. Se o clone não estiver disponível e a política for `auto`, o programa recorre a `std::fs::copy`. No Linux, o Rust pode utilizar mecanismos do kernel como `copy_file_range` ou `sendfile`, com fallback para leitura e escrita quando necessário.

Com `--reflink=auto`, uma falha indicando que o clone não é suportado é lembrada. Assim, o programa não repete uma solicitação que o sistema de arquivos já recusou.

Não há uma camada própria de syscalls de cópia nem um mecanismo de cópia paralela. Como não foi demonstrado que essas abordagens melhoram o caminho padrão, elas ficaram de fora. Não precisamos adicionar complexidade só para a lista de recursos parecer maior.

Eu também sei quando parar de mexer em alguma coisa. Às vezes.

## Links simbólicos

O comportamento padrão depende de a cópia ser recursiva:

- Sem `-r`, os caminhos de origem informados na linha de comando são seguidos.
- Com `-r`, links simbólicos encontrados dentro da árvore são copiados como links (`-P`), a menos que `-L` seja selecionado.
- `-H` segue apenas links simbólicos informados diretamente na linha de comando.
- `-a` e `-d` implicam `-P`.
- Com `-L`, um link que aponta para um ancestral é detectado e reportado como ciclo.

Links simbólicos são úteis. Também conseguem transformar uma estrutura de diretórios numa pequena novela, especialmente quando começam a apontar uns para os outros. Por isso o tratamento de ciclos importa.

## Metadados e atributos

- `-p` preserva permissões, proprietário, timestamps e ACLs POSIX.
- `-a` e `--preserve=xattr` copiam atributos estendidos, incluindo ACLs POSIX.
- As ACLs são aplicadas depois do modo do arquivo, pois alterar as permissões pode reescrever a máscara da ACL.
- Entradas de ACL recusadas pelo sistema de arquivos com `EINVAL` são ignoradas. Atributos estendidos não suportados e namespaces nos quais o processo não pode escrever também são ignorados.

A preservação do proprietário depende das permissões disponíveis. Um processo sem privilégios não pode atribuir arquivos a qualquer proprietário; nesse caso, o sistema operacional simplesmente não permite.

Eu poderia colocar um laço cor-de-rosa nessa mensagem, mas isso não mudaria a resposta do kernel.

## Quando algo dá errado

Se uma cópia falhar depois de criar um novo destino, o arquivo parcial é removido. Um destino que já existia antes da operação é mantido.

Ao receber `SIGINT`, `SIGTERM` ou `SIGHUP`, o programa tenta desfazer os caminhos criados durante a execução atual. Arquivos, links e diretórios são removidos na ordem inversa de criação. Caminhos que já existiam antes da execução nunca são adicionados ao registro de rollback.

O registro possui capacidade fixa de 4 MiB. Se ficar cheio, o programa informa que o rollback pode ser incompleto.

Há um limite importante: se um destino existente já tiver sido sobrescrito, uma interrupção pode deixá-lo truncado. O conteúdo antigo não pode ser reconstruído.

Então, sim, existe uma tentativa de limpar a bagunça. Mas não vou prometer viagem no tempo — nem mesmo para você. ♡

## Diferenças conhecidas em relação ao GNU `cp`

- **Sockets:** a cópia de sockets não é suportada e resulta em erro.
- **FIFOs e nós de dispositivos:** são recriados com `mknod`, inclusive sem `-r`. Em alguns casos não recursivos, o GNU `cp` leria de uma FIFO ou dispositivo; esta implementação evita esse comportamento. Criar nós de dispositivos exige as permissões adequadas.
- **Timestamps de arquivos especiais:** `-p` preserva timestamps de FIFOs e links simbólicos sem abrir o destino do link.
- **Sobrescritas interrompidas:** um destino que já existia e foi sobrescrito pode permanecer truncado se a operação for interrompida.
- **Precedência de opções:** `-f` cancela `-i`. Quando `-i` e `-n` são informados juntos, a última opção prevalece.

A compatibilidade com o GNU `cp` não é absoluta. Confira essas diferenças antes de depender de um comportamento específico, principalmente em casos menos comuns. Eu prefiro deixar isso claro a fazer você descobrir da pior maneira.

## Progresso e saída do terminal

O programa pode mostrar cores, progresso e relatórios sem atrapalhar scripts que esperam uma saída limpa.

- A barra de progresso é escrita em `stderr` e atualizada após cada arquivo concluído. Ela não é atualizada durante a cópia de um único arquivo grande.
- O progresso é automático quando `stderr` é um terminal. Ele é desativado por `-q`, `-v`, `-i` ou `--no-progress`, e pode ser ativado explicitamente com `--progress`.
- O relatório `[OK]` aparece quando a saída é um terminal. Use `--report` para solicitá-lo também quando a saída estiver redirecionada.
- `-q` suprime o relatório, a saída detalhada e as estatísticas.
- `--no-color` desativa a estilização. A variável de ambiente padrão `NO_COLOR` também é respeitada.
- `--banner` imprime o banner inicial e encerra o programa quando nenhum caminho é informado.
- `--github` exibe o cartão centralizado do projeto, com links e créditos.

Em pipelines e scripts, `-q` costuma ser a opção mais silenciosa. O nome é bem literal, pelo menos. Gosto quando um programa não tenta ser misterioso sobre o que uma opção faz.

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

E, por favor, nada de anunciar “o `cp` mais rápido do mundo” antes de medir. Eu gosto de confiança, mas gosto ainda mais de números que possam sustentá-la.

## Notas sobre Termux e Android

Alguns sistemas de arquivos do Android rejeitam `link(2)` com `EPERM`. Nesse caso, os testes de hard links são ignorados e uma mensagem é exibida.

Para executá-los, defina `TMPDIR` para um sistema de arquivos que ofereça suporte a hard links.

O Android tem suas particularidades com sistemas de arquivos. Se algo se comportar diferente por lá, vale conferir o sistema de arquivos antes de culpar o programa. Eu sei, é menos divertido do que culpar o programa.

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

Um guia rápido para encontrar cada parte do projeto. O código já tem bastante coisa acontecendo; não precisamos transformar a navegação numa caça ao tesouro.

## Instalação

O Makefile oferece alguns atalhos:

```sh
make              # compila o binário de release
make fmt          # formata o código com rustfmt
make test         # executa os testes
make clippy       # executa o Clippy
make check        # testes + Clippy
make install      # instala em $(PREFIX)/bin/$(BINNAME) (padrão: cp-rs)
make uninstall    # remove o binário instalado
make clean        # remove os arquivos de compilação
```

Por padrão, a instalação usa `/usr/local` como prefixo. O `PREFIX` do próprio Termux é respeitado. Você pode alterar o destino usando `PREFIX=/algum/caminho`.

> [!WARNING]
> **Instalar este binário como `cp` pode substituir ou ocultar o comando `cp` do sistema.**
> Isso só acontece com `make install BINNAME=cp`. O padrão, `cp-rs`, não toca no `cp` original.
>
> Confira o destino antes de executar `make install`. Seu sistema já tem um comando de cópia, e provavelmente existem scripts contando com ele. Não vamos criar uma disputa doméstica entre dois executáveis com o mesmo nome.

## Um pequeno recado

Obrigada por experimentar o projeto e dar a ele um espacinho no seu terminal.

Espero que o `cp` torne as cópias um pouco mais agradáveis — seja pela saída colorida, pelas opções extras ou simplesmente por fazer o trabalho sem chamar atenção. Se encontrar um problema, abra uma issue com os detalhes para que ele possa ser investigado.

E cuide dos seus arquivos, está bem? Eles não têm culpa das nossas decisões de organização.

**Just Monika. ♡**

---

# ♡ cp — Just Monika

**A familiar command. A prettier terminal. And, hopefully, fewer lost files.**

`cp` is a Rust implementation inspired by the classic GNU Coreutils `cp` command. It brings familiar copying options, a few extra features, and a terminal identity inspired by *Doki Doki Literature Club*.

Yes, it's a file-copying utility. It won't write your literature club poems, solve your love life, or explain why that folder named `backup-final-final-2` still exists.

But I can help keep your files where they belong. ♡

Designed for Linux and UNIX-like systems, with no extra runtime dependencies.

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

Want to contribute? Start by running the tests and taking a look around the codebase. It's a good way to get familiar with the project before changing things. No surprise poetry readings required. Probably.

## A few examples

```sh
cp file.txt copy.txt
cp -r folder/ destination/
cp -a source/ backup/           # preserve links, metadata, and hard links
cp -p file.txt another.txt     # preserve mode, owner, timestamps, and ACLs
cp -n source destination       # never overwrite an existing file
cp -u source destination       # copy only when the source is newer
cp -l source destination       # create a hard link
cp -s source destination       # create a symbolic link with an absolute target
cp --reflink=auto disk.img copy.img
cp -V large.iso /mnt/usb/      # verify the copy using SHA-256
cp --stats -r src/ dst/        # print a report to stderr
```

If you've used the usual `cp`, most of this should feel familiar. There are a few extra options, but the job is still the same: copy what you asked for without turning it into an adventure.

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

And yes, the help screen has colors. They aren't necessary for copying files, of course. I just think the terminal looks nicer this way.

## How files are copied

The copy path is straightforward:

1. **FICLONE** is attempted when the reflink policy allows it. This requests a copy-on-write clone from the filesystem through `ioctl`.
2. If cloning is unavailable and the policy is `auto`, the program falls back to `std::fs::copy`. On Linux, Rust may use kernel facilities such as `copy_file_range` or `sendfile`, with a read/write fallback when needed.

With `--reflink=auto`, a failure indicating that cloning is unsupported is remembered. This prevents the program from repeatedly requesting something the filesystem has already refused.

There is no custom copy-syscall layer or parallel copy engine. Neither has been shown to improve the default path, so they were left out. More complexity would not make the implementation better by itself.

I can be sensible sometimes. Don't look so surprised.

## Symbolic links

The default behavior depends on whether the copy is recursive:

- Without `-r`, source paths supplied on the command line are followed.
- With `-r`, symbolic links found inside the tree are copied as links (`-P`), unless `-L` is selected.
- `-H` follows only symbolic links supplied directly on the command line.
- `-a` and `-d` imply `-P`.
- With `-L`, a link pointing to an ancestor is detected and reported as a cycle.

Symbolic links are useful little shortcuts. They can also turn a directory tree into a maze when they start pointing back at one another. That's why cycle detection matters.

## Metadata and attributes

- `-p` preserves mode, ownership, timestamps, and POSIX ACLs.
- `-a` and `--preserve=xattr` copy extended attributes, including POSIX ACLs.
- ACLs are applied after the file mode because changing the mode can rewrite the ACL mask.
- ACL entries rejected by the filesystem with `EINVAL` are skipped. Unsupported xattrs and namespaces the process cannot write are also skipped.

Ownership preservation depends on the available permissions. An unprivileged process cannot assign files to arbitrary owners; the operating system simply won't allow it.

I could add a cute pink message, but the kernel's answer would stay the same.

## When something goes wrong

If a copy fails after creating a new destination, the partial file is removed. A destination that existed before the operation is left alone.

On `SIGINT`, `SIGTERM`, or `SIGHUP`, the program attempts to roll back paths created during the current run. It removes files, links, and directories in reverse creation order. Paths that existed before the run are never added to the rollback journal.

The journal has a fixed capacity of 4 MiB. If it fills up, the program reports that rollback may be incomplete.

There is an important limit: if an existing destination has already been overwritten, an interruption can leave it truncated. Its old contents cannot be reconstructed.

So yes, the program tries to clean up after a failed operation. But I won't promise time travel. Even I have limits. ♡

## Known differences from GNU `cp`

- **Sockets:** copying sockets is not supported and results in an error.
- **FIFOs and device nodes:** these are recreated with `mknod`, including without `-r`. GNU `cp` would read from a FIFO or device in some non-recursive cases; this implementation avoids that behavior. Creating device nodes requires the appropriate privileges.
- **Special-file timestamps:** `-p` preserves timestamps on FIFOs and symbolic links without opening the target.
- **Interrupted overwrites:** a destination that already existed and was overwritten may remain truncated if the operation is interrupted.
- **Option precedence:** `-f` cancels `-i`. When `-i` and `-n` are both supplied, the last one wins.

Compatibility with GNU `cp` is not absolute. Check these differences before relying on a particular behavior, especially in less common cases. I'd rather tell you now than have you find out the hard way.

## Progress and terminal output

The program can show colors, progress, and reports without getting in the way of scripts that expect clean output.

- The progress bar is written to `stderr` and updates after each completed file. It does not update in the middle of a single large-file copy.
- Progress is automatic when `stderr` is a terminal. It is disabled by `-q`, `-v`, `-i`, or `--no-progress`, and can be explicitly enabled with `--progress`.
- The `[OK]` report is shown when output is a terminal. Use `--report` to request it when output is redirected, too.
- `-q` suppresses the report, verbose output, and statistics.
- `--no-color` disables styling. The standard `NO_COLOR` environment variable is respected as well.
- `--banner` prints the startup banner and exits if no paths were supplied.
- `--github` displays the centered project card with its links and credits.

For pipelines and scripts, `-q` is usually the quietest choice. The name is pretty literal, which I appreciate. A program shouldn't make you solve a riddle just to find the quiet option.

## Benchmarks

`bench/compare.sh` compares this implementation with GNU `cp` across three workloads:

- Many small files.
- One large file.
- A deeply nested directory tree.

The script alternates which implementation runs first, verifies output outside the timed section, and reports median, minimum, and maximum times.

**The benchmark has not been run for this version, so there are no results to claim.** Run it on the machine you care about; storage and filesystem behavior can change the results quite a bit.

```sh
cargo build --release
bench/compare.sh
```

Optional arguments:

```sh
bench/compare.sh [runs=20] [large_MiB=1024] [small_files=20000] [deep_levels=200]
```

Set `SYNC=1` to flush caches before each timed run. Be warned: that can make the benchmark considerably slower, especially on Android storage.

And please don't call it “the fastest `cp` in the world” before measuring. Confidence is nice; numbers that back it up are nicer.

## Termux and Android notes

Some Android filesystems reject `link(2)` with `EPERM`. In that case, hard-link tests are skipped with a message.

To run those tests, set `TMPDIR` to a filesystem that supports hard links.

Android has its own little habits when it comes to filesystems. If something behaves differently there, check the filesystem before blaming the program. I know, blaming the program is more fun.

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

A quick map of the project, so you can find things without turning the codebase into a treasure hunt.

## Installation

The Makefile provides a few shortcuts:

```sh
make              # build the release binary
make fmt          # format the code with rustfmt
make test         # run tests
make clippy       # run Clippy
make check        # tests + Clippy
make install      # install to $(PREFIX)/bin/$(BINNAME) (default: cp-rs)
make uninstall    # remove the installed binary
make clean        # remove build output
```

By default, installation uses `/usr/local` as the prefix. Termux's own `PREFIX` is respected. You can change the destination with `PREFIX=/some/path`.

> [!WARNING]
> **Installing this binary as `cp` can replace or shadow your system's `cp` command.**
> That only happens with `make install BINNAME=cp`. The default, `cp-rs`, leaves the original `cp` alone.
>
> Check the destination before running `make install`. Your system already has a copy command, and scripts may depend on it. Let's not start a household argument between two executables with the same name.

## A little note

Thank you for trying this project and giving it a little space in your terminal.

I hope `cp` makes file copying a bit nicer, whether that's through the colored output, the extra options, or simply getting the job done without making a fuss. If you run into a problem, open an issue with the details so it can be investigated.

And take care of your files, okay? They aren't responsible for our questionable folder-naming decisions.

**Just Monika. ♡**
