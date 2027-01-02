@export
Feature: A push of one level

  Background:
    Given the add-in has pushed the rooms, doors and FF&E

  Scenario: Pushing one level leaves the other levels as they were
    When the rooms of one level only are pushed again
    Then the server still holds every room of every level
