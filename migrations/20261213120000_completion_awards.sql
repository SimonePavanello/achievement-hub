-- Milestone 4c: completion awards.
--
-- The highest award a player holds for a game, as the provider reports it (RetroAchievements:
-- beaten in softcore or hardcore mode, completed, mastered). NULL while the player has none, or
-- when the provider has no awards. Its time is NULL when the provider does not report it.

ALTER TABLE game_progress
    ADD COLUMN completion_award    TEXT,
    ADD COLUMN completion_award_at TIMESTAMPTZ,
    ADD CONSTRAINT ck_game_progress_completion_award CHECK (
        completion_award IN ('beaten_softcore', 'beaten_hardcore', 'completed', 'mastered')
    ),
    ADD CONSTRAINT ck_game_progress_completion_award_at CHECK (
        completion_award_at IS NULL OR completion_award IS NOT NULL
    );
